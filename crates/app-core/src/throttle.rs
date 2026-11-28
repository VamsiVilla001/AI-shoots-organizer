//! Slows down anyone guessing passwords.
//!
//! Every account is protected by an Argon2id hash, which makes one guess
//! expensive but not rare: without a limit, a person (or a script) could try
//! as many passwords as the machine can hash. [`AttemptLimiter`] counts
//! failures per key (here: per account email) and refuses further attempts for
//! a while once there have been too many.
//!
//! The lock-out grows when it is earned again: the first costs
//! [`Policy::lockout`], each repeat doubles it up to [`Policy::max_lockout`].
//! A correct password clears the key.
//!
//! A limit per account means anyone who knows an email can lock that person
//! out for a few minutes. That is the cost of having a limit at all; the
//! first lock-out is short so that it is a nuisance and not an outage.
//!
//! Time is passed in rather than read, so the tests do not sleep.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use parking_lot::Mutex;

/// How strict the limiter is.
#[derive(Debug, Clone, Copy)]
pub struct Policy {
    /// Failures inside [`Policy::window`] that trigger a lock-out.
    pub max_failures: u32,
    /// Failures older than this are forgotten.
    pub window: Duration,
    /// The first lock-out. Each later one doubles.
    pub lockout: Duration,
    pub max_lockout: Duration,
    /// Upper bound on keys remembered, so a stream of made-up emails cannot
    /// grow the table without limit.
    pub max_keys: usize,
}

impl Policy {
    /// What sign-in uses: 5 wrong passwords in 10 minutes lock the account
    /// for 5 minutes, then 10, 20, 40 and at most an hour.
    pub const SIGN_IN: Policy = Policy {
        max_failures: 5,
        window: Duration::from_secs(10 * 60),
        lockout: Duration::from_secs(5 * 60),
        max_lockout: Duration::from_secs(60 * 60),
        max_keys: 20_000,
    };
}

#[derive(Debug, Clone, Copy)]
struct Entry {
    failures: u32,
    window_start: Instant,
    /// Lock-outs earned so far, which sets how long the next one is.
    strikes: u32,
    locked_until: Option<Instant>,
    last_activity: Instant,
}

pub struct AttemptLimiter {
    policy: Policy,
    entries: Mutex<HashMap<String, Entry>>,
}

impl AttemptLimiter {
    pub fn new(policy: Policy) -> Self {
        Self {
            policy,
            entries: Mutex::new(HashMap::new()),
        }
    }

    /// `Err(how long to wait)` while `key` is locked out.
    pub fn check(&self, key: &str) -> Result<(), Duration> {
        self.check_at(key, Instant::now())
    }

    pub fn record_failure(&self, key: &str) {
        self.record_failure_at(key, Instant::now());
    }

    /// A correct password: the key starts again from nothing.
    pub fn record_success(&self, key: &str) {
        self.entries.lock().remove(key);
    }

    pub fn check_at(&self, key: &str, now: Instant) -> Result<(), Duration> {
        let entries = self.entries.lock();
        match entries.get(key).and_then(|entry| entry.locked_until) {
            Some(until) if until > now => Err(until - now),
            _ => Ok(()),
        }
    }

    pub fn record_failure_at(&self, key: &str, now: Instant) {
        let mut entries = self.entries.lock();
        if !entries.contains_key(key) && entries.len() >= self.policy.max_keys {
            self.make_room(&mut entries, now);
        }
        let entry = entries.entry(key.to_owned()).or_insert(Entry {
            failures: 0,
            window_start: now,
            strikes: 0,
            locked_until: None,
            last_activity: now,
        });
        entry.last_activity = now;
        if now.duration_since(entry.window_start) > self.policy.window {
            entry.failures = 0;
            entry.window_start = now;
        }
        // An attempt made while locked out is not allowed to run in the first
        // place; if one is recorded anyway it does not extend the lock-out.
        if entry.locked_until.is_some_and(|until| until > now) {
            return;
        }
        entry.failures += 1;
        if entry.failures >= self.policy.max_failures {
            let factor = 1u32 << entry.strikes.min(16);
            let wait = self.policy.lockout.saturating_mul(factor).min(self.policy.max_lockout);
            entry.locked_until = Some(now + wait);
            entry.strikes += 1;
            entry.failures = 0;
            entry.window_start = now;
        }
    }

    /// Forgets keys that are no longer doing anything. If the table is still
    /// full after that, the least recently used keys go.
    fn make_room(&self, entries: &mut HashMap<String, Entry>, now: Instant) {
        entries.retain(|_, entry| {
            let locked = entry.locked_until.is_some_and(|until| until > now);
            // Strikes are remembered for as long as the longest lock-out, so
            // a patient guesser does not get a fresh start every window.
            let recent = now.duration_since(entry.last_activity) <= self.policy.window.max(self.policy.max_lockout);
            locked || recent
        });
        if entries.len() >= self.policy.max_keys {
            let mut by_age: Vec<(Instant, String)> = entries
                .iter()
                .filter(|(_, entry)| entry.locked_until.is_none_or(|until| until <= now))
                .map(|(key, entry)| (entry.last_activity, key.clone()))
                .collect();
            by_age.sort();
            let excess = entries.len() + 1 - self.policy.max_keys;
            for (_, key) in by_age.into_iter().take(excess) {
                entries.remove(&key);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const POLICY: Policy = Policy {
        max_failures: 3,
        window: Duration::from_secs(60),
        lockout: Duration::from_secs(10),
        max_lockout: Duration::from_secs(40),
        max_keys: 4,
    };

    fn at(base: Instant, seconds: u64) -> Instant {
        base + Duration::from_secs(seconds)
    }

    #[test]
    fn allows_attempts_until_the_limit_and_then_refuses() {
        let limiter = AttemptLimiter::new(POLICY);
        let t0 = Instant::now();
        for second in 0..2 {
            assert!(limiter.check_at("a", at(t0, second)).is_ok());
            limiter.record_failure_at("a", at(t0, second));
        }
        // Two failures so far: one more try is allowed, and it is the third.
        assert!(limiter.check_at("a", at(t0, 2)).is_ok());
        limiter.record_failure_at("a", at(t0, 2));
        let wait = limiter.check_at("a", at(t0, 3)).unwrap_err();
        assert!(
            wait <= Duration::from_secs(10) && wait > Duration::from_secs(5),
            "{wait:?}"
        );
    }

    #[test]
    fn the_lockout_ends_and_the_next_one_is_longer() {
        let limiter = AttemptLimiter::new(POLICY);
        let t0 = Instant::now();
        for _ in 0..3 {
            limiter.record_failure_at("a", t0);
        }
        assert!(limiter.check_at("a", at(t0, 9)).is_err());
        assert!(limiter.check_at("a", at(t0, 10)).is_ok(), "first lock-out is 10 s");
        for _ in 0..3 {
            limiter.record_failure_at("a", at(t0, 11));
        }
        assert!(limiter.check_at("a", at(t0, 30)).is_err(), "second lock-out is 20 s");
        assert!(limiter.check_at("a", at(t0, 31)).is_ok());
        for _ in 0..3 {
            limiter.record_failure_at("a", at(t0, 32));
        }
        for _ in 0..3 {
            limiter.record_failure_at("a", at(t0, 73));
        }
        // 10, 20, 40, then capped at 40 rather than 80.
        assert!(limiter.check_at("a", at(t0, 73 + 39)).is_err());
        assert!(limiter.check_at("a", at(t0, 73 + 40)).is_ok());
    }

    #[test]
    fn a_correct_password_clears_the_count() {
        let limiter = AttemptLimiter::new(POLICY);
        let t0 = Instant::now();
        limiter.record_failure_at("a", t0);
        limiter.record_failure_at("a", t0);
        limiter.record_success("a");
        limiter.record_failure_at("a", at(t0, 1));
        limiter.record_failure_at("a", at(t0, 1));
        assert!(
            limiter.check_at("a", at(t0, 2)).is_ok(),
            "the earlier two no longer count"
        );
    }

    #[test]
    fn failures_spread_over_more_than_the_window_do_not_add_up() {
        let limiter = AttemptLimiter::new(POLICY);
        let t0 = Instant::now();
        limiter.record_failure_at("a", t0);
        limiter.record_failure_at("a", at(t0, 30));
        limiter.record_failure_at("a", at(t0, 100));
        assert!(limiter.check_at("a", at(t0, 101)).is_ok());
    }

    #[test]
    fn keys_do_not_affect_each_other() {
        let limiter = AttemptLimiter::new(POLICY);
        let t0 = Instant::now();
        for _ in 0..3 {
            limiter.record_failure_at("a", t0);
        }
        assert!(limiter.check_at("a", at(t0, 1)).is_err());
        assert!(limiter.check_at("b", at(t0, 1)).is_ok());
    }

    #[test]
    fn the_table_stays_bounded_and_keeps_locked_keys() {
        let limiter = AttemptLimiter::new(POLICY);
        let t0 = Instant::now();
        for _ in 0..3 {
            limiter.record_failure_at("locked", t0);
        }
        // All of this happens while the 10 s lock-out is still running.
        for n in 0..20u64 {
            limiter.record_failure_at(&format!("noise-{n}"), at(t0, 1 + n / 4));
        }
        assert!(limiter.entries.lock().len() <= POLICY.max_keys);
        assert!(
            limiter.check_at("locked", at(t0, 6)).is_err(),
            "a locked-out account is not forgotten because of other noise"
        );
    }
}
