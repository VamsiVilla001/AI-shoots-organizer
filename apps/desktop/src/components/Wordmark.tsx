/**
 * The SKWAD lockup used in the sidebars and on the sign-in screen.
 *
 * The app icon (`app-icon.svg`) sits to the left of the wordmark, which keeps
 * "Media Organiser" below it.
 *
 * Two rules from the brand system shape this component:
 *
 * - **Always the drawn files — never rebuild, re-space or recolour.** So the
 *   wordmark is the official SVG, and a dark ground gets `wordmark-light.svg`
 *   (Cream) rather than a CSS-tinted copy of the dark one.
 * - **Descriptive text is never attached to the mark as a unit.** "Media
 *   Organiser" is therefore set apart as mono microcopy under the wordmark's
 *   clearspace, not welded into a custom lockup.
 *
 * The descriptor's size follows the wordmark's width, so the two keep matching
 * edges at every size (see the stylesheet).
 */

import { useUi } from '../store'

export function Wordmark({ label = 'Media Organiser', className }: { label?: string; className?: string }) {
  const theme = useUi((state) => state.theme)
  // Cream on dark grounds, Cocoa on light: the brand ships one drawn file for
  // each, and picking the wrong one is what made the mark disappear in dark
  // mode before.
  const file = theme === 'dark' ? 'wordmark-light.svg' : 'wordmark-dark-colour.svg'

  return (
    <div className={className ? `wordmark ${className}` : 'wordmark'}>
      <img className="wordmark-mark" src="/logo/app-icon.svg" alt="" />
      <div className="wordmark-text">
        <img src={`/logo/${file}`} alt="SKWAD" />
        {label && <span className="wordmark-label">{label}</span>}
      </div>
    </div>
  )
}
