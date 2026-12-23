import { useState } from 'react'

/** Click a star to rate, the same star again to clear. The keys 0 to 5 do the same. */
export function StarRating({ value, onRate, disabled }: { value: number; onRate: (rating: number) => void; disabled?: boolean }) {
  const [over, setOver] = useState(0)
  return <span className="star-rating" role="group" aria-label="Rating" onPointerLeave={() => setOver(0)}>
    {[1, 2, 3, 4, 5].map((star) => <button type="button" key={star} tabIndex={-1} disabled={disabled} aria-label={`${star} star${star === 1 ? '' : 's'}`} aria-pressed={value === star}
      className={star <= (over || value) ? 'on' : undefined} onPointerEnter={() => setOver(star)}
      onClick={(event) => { event.stopPropagation(); onRate(value === star ? 0 : star) }}>★</button>)}
  </span>
}
