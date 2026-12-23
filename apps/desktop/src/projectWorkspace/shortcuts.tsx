import { WorkspaceDialog } from './WorkspaceDialog'

const GROUPS: Array<[string, Array<[string[], string]>]> = [
  ['Anywhere', [[['Ctrl', 'K'], 'Search and go to'], [['Alt', '←'], 'Back'], [['Alt', '→'], 'Forward'], [['?'], 'This list']]],
  ['Looking at a photo or video', [[['←'], 'Previous file'], [['→'], 'Next file'], [['↑'], 'Previous photo or video frame'], [['↓'], 'Next photo or video frame'], [['+'], 'Zoom in'], [['−'], 'Zoom out'], [['Z'], 'Fit the whole picture'], [['N'], 'Name the next face'], [['B'], 'Show or hide face boxes'], [['I'], 'People, tags and details'], [['Esc'], 'Close']]],
  ['Rating', [[['1', '–', '5'], 'Stars'], [['0'], 'Clear stars'], [['P'], 'Pick'], [['X'], 'Reject']]],
  ['In a list of files', [[['Enter'], 'Open'], [['Space'], 'Select'], [['Ctrl', 'click'], 'Select one more'], [['Shift', 'click'], 'Select a range']]],
  ['Naming one by one', [[['Enter'], 'Save and go on'], [['↓'], 'Pick someone already named'], [['Ctrl', '→'], 'Skip for now']]],
]

export function Shortcuts({ onClose }: { onClose: () => void }) {
  return <WorkspaceDialog title="Keyboard shortcuts" onClose={onClose}>
    <div className="shortcuts">{GROUPS.map(([title, keys]) => <section key={title}>
      <h3>{title}</h3>
      <dl>{keys.map(([combo, what]) => <div key={what}><dt>{combo.map((key, i) => (key === '–' ? <span key={i}>to</span> : <kbd key={i}>{key}</kbd>))}</dt><dd>{what}</dd></div>)}</dl>
    </section>)}</div>
  </WorkspaceDialog>
}
