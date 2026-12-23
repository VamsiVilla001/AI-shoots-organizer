/**
 * A sample event for the preview and the end-to-end tests (`?rich`): drawn people who look
 * the same from photo to photo, with their face boxes. Never imported by the application.
 */

export interface SamplePerson {
  id: number
  /** Unnamed people have none yet. */
  name: string | null
  team: string | null
  skin: string
  hair: string
  shirt: string
  style: number
}

const SKINS = ['#e8b48c', '#c98d62', '#a86c45', '#8a5433', '#d9a077', '#b87a50']
const HAIR = ['#1b1512', '#2c1d14', '#4a3020', '#6b6660', '#14110f']
const SHIRTS = ['#1f2a44', '#7a2e2a', '#2f5d50', '#d3cfc6', '#3b3a38', '#b98216', '#5a4a78', '#255d7a']
const NAMES: Array<[string, string]> = [['Aarav', 'Team Ember'], ['Meera', 'Team Nova'], ['Kabir', 'Team Ember'], ['Zoya', 'Team Nova'], ['Ishaan', 'Crew'], ['Tara', 'Crew'], ['Vihaan', 'Team Ember'], ['Naina', 'Hosts']]

export const FIRST_MEDIA = 1001
export const MEDIA_COUNT = 48

/** Fourteen people: the first eight are named, the rest are still to be. */
export const samplePeople: SamplePerson[] = Array.from({ length: 14 }, (_, i) => ({
  id: i + 1,
  name: NAMES[i]?.[0] ?? null,
  team: NAMES[i]?.[1] ?? null,
  skin: SKINS[(i * 5) % SKINS.length]!,
  hair: HAIR[(i * 3) % HAIR.length]!,
  shirt: SHIRTS[(i * 3) % SHIRTS.length]!,
  style: i % 4,
}))

export interface SampleFace {
  person: SamplePerson
  x: number
  y: number
  w: number
  h: number
}

/** The same numbers every time for the same photo. */
function dice(seed: number) {
  let state = (seed * 2654435761) >>> 0
  return () => {
    state = (state * 1664525 + 1013904223) >>> 0
    return state / 4294967296
  }
}

const portrait = (mediaId: number) => mediaId % 7 === 0
export const sizeOf = (mediaId: number): [number, number] => (portrait(mediaId) ? [1080, 1620] : [1620, 1080])

export function facesIn(mediaId: number): SampleFace[] {
  if (mediaId < FIRST_MEDIA) return []
  const roll = dice(mediaId)
  const [width, height] = sizeOf(mediaId)
  const count = portrait(mediaId) ? 1 + Math.floor(roll() * 2) : 1 + Math.floor(roll() * 5)
  const chosen: number[] = []
  while (chosen.length < count) {
    const pick = Math.floor(roll() * samplePeople.length)
    if (!chosen.includes(pick)) chosen.push(pick)
  }
  return chosen.map((index, place) => {
    const across = (0.09 + roll() * 0.05) * (portrait(mediaId) ? 1.7 : 1)
    const h = (across * width * 1.25) / height
    return { person: samplePeople[index]!, x: (place + 0.5) / count - across / 2 + (roll() - 0.5) * 0.04, y: 0.2 + roll() * 0.18, w: across, h }
  })
}

/** The photo itself, as SVG. */
export function pictureFor(mediaId: number): string {
  const [w, h] = sizeOf(mediaId)
  const roll = dice(mediaId + 7)
  const hue = Math.floor(roll() * 360)
  const lights = Array.from({ length: 5 }, (_, i) => `<path d="M${(i + 0.5) * (w / 5)} 0 l-90 ${h * 0.7} h180 z" fill="hsl(${(hue + i * 24) % 360} 70% 60% / .13)"/>`).join('')
  const people = facesIn(mediaId).map(({ person, x, y, w: fw, h: fh }) => {
    const cx = (x + fw / 2) * w, cy = (y + fh / 2) * h, rx = (fw * w) / 2, ry = (fh * h) / 2
    const hair = [
      `<path d="M${cx - rx * 1.05} ${cy - ry * 0.15} a${rx * 1.05} ${ry * 1.05} 0 0 1 ${rx * 2.1} 0 q${-rx * 0.5} ${-ry * 0.45} ${-rx * 1.05} ${-ry * 0.4} t${-rx * 1.05} ${ry * 0.4}z" fill="${person.hair}"/>`,
      `<path d="M${cx - rx * 1.2} ${cy + ry * 0.9} V${cy - ry * 0.2} a${rx * 1.2} ${ry * 1.1} 0 0 1 ${rx * 2.4} 0 V${cy + ry * 0.9} h${-rx * 0.35} V${cy - ry * 0.25} q${-rx * 0.85} ${-ry * 0.4} ${-rx * 1.7} 0 V${cy + ry * 0.9}z" fill="${person.hair}"/>`,
      `<rect x="${cx - rx * 1.05}" y="${cy - ry * 1.12}" width="${rx * 2.1}" height="${ry * 0.55}" rx="${rx * 0.3}" fill="${person.shirt}"/><rect x="${cx - rx * 0.3}" y="${cy - ry * 0.68}" width="${rx * 1.6}" height="${ry * 0.14}" fill="${person.shirt}"/>`,
      `<path d="M${cx - rx} ${cy - ry * 0.35} a${rx} ${ry * 0.8} 0 0 1 ${rx * 2} 0z" fill="${person.hair}"/><path d="M${cx - rx * 0.95} ${cy + ry * 0.2} a${rx * 0.95} ${ry * 0.85} 0 0 0 ${rx * 1.9} 0 l${-rx * 0.3} ${ry * 0.1} h${-rx * 1.3}z" fill="${person.hair}"/>`,
    ][person.style]
    return `<path d="M${cx - rx * 2.3} ${h} q0 ${-(h - cy) * 0.75} ${rx * 1.6} ${-(h - cy) + ry * 1.15} h${rx * 1.4} q${rx * 1.6} ${(h - cy) * 0.12} ${rx * 1.6} ${h - cy - ry * 1.15}z" fill="${person.shirt}"/>
<rect x="${cx - rx * 0.42}" y="${cy + ry * 0.5}" width="${rx * 0.84}" height="${ry}" fill="${person.skin}"/>
<ellipse cx="${cx}" cy="${cy}" rx="${rx}" ry="${ry}" fill="${person.skin}"/>${hair}
<circle cx="${cx - rx * 0.38}" cy="${cy}" r="${rx * 0.09}" fill="#15110e"/><circle cx="${cx + rx * 0.38}" cy="${cy}" r="${rx * 0.09}" fill="#15110e"/>
<path d="M${cx - rx * 0.28} ${cy + ry * 0.5} q${rx * 0.28} ${ry * 0.16} ${rx * 0.56} 0" stroke="#5b2d20" stroke-width="${rx * 0.07}" fill="none"/>`
  }).join('')
  return `<svg xmlns="http://www.w3.org/2000/svg" width="${w}" height="${h}" viewBox="0 0 ${w} ${h}"><defs><linearGradient id="b" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="hsl(${hue} 35% 16%)"/><stop offset="1" stop-color="hsl(${(hue + 40) % 360} 28% 34%)"/></linearGradient></defs><rect width="100%" height="100%" fill="url(#b)"/>${lights}<rect y="${h * 0.86}" width="100%" height="${h * 0.14}" fill="hsl(${hue} 25% 12%)"/>${people}</svg>`
}
