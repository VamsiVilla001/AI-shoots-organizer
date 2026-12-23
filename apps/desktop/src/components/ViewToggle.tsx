export type ViewLayout = 'tiles' | 'list'

/** The Tiles / List switch shared by the people list and the media grid, with a size for tiles. */
export function ViewToggle({ value, onChange, size, onSize }: { value: ViewLayout; onChange: (next: ViewLayout) => void; size?: number; onSize?: (next: number) => void }) {
  return <>
    <div className="pw-segment" role="group" aria-label="View">
      <button type="button" aria-pressed={value === 'tiles'} onClick={() => onChange('tiles')}>Tiles</button>
      <button type="button" aria-pressed={value === 'list'} onClick={() => onChange('list')}>List</button>
    </div>
    {onSize && value === 'tiles' && <label className="tile-size"><span className="sr-only">Tile size</span><input type="range" min={120} max={380} step={20} value={size} title="Tile size" onChange={(event) => onSize(Number(event.target.value))} /></label>}
  </>
}
