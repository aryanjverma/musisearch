// OpenSheetMusicDisplay helpers. OSMD is large, so it's loaded on demand (its own chunk).
import type { IOSMDOptions, OpenSheetMusicDisplay } from 'opensheetmusicdisplay'

let osmdModule: Promise<typeof import('opensheetmusicdisplay')> | null = null

export function loadOsmdModule() {
  if (!osmdModule) osmdModule = import('opensheetmusicdisplay')
  return osmdModule
}

const BASE_OPTIONS: IOSMDOptions = {
  backend: 'svg',
  autoResize: false,
  drawTitle: false,
  drawSubtitle: false,
  drawComposer: false,
  drawLyricist: false,
  drawCredits: false,
  drawPartNames: false,
  drawPartAbbreviations: false,
  drawMetronomeMarks: false,
  drawMeasureNumbers: true,
  drawingParameters: 'compact',
}

export async function createOsmd(container: HTMLElement, options: IOSMDOptions = {}): Promise<OpenSheetMusicDisplay> {
  const { OpenSheetMusicDisplay } = await loadOsmdModule()
  return new OpenSheetMusicDisplay(container, { ...BASE_OPTIONS, ...options })
}

/** Restrict rendering to ordinal (1-based) measures [from, to], clamped to the sheet. */
export function setDrawRange(osmd: OpenSheetMusicDisplay, from: number, to: number) {
  const count = osmd.Sheet.SourceMeasures.length
  const lo = Math.max(0, Math.min(count - 1, from - 1))
  const hi = Math.max(lo, Math.min(count - 1, to - 1))
  osmd.EngravingRules.MinMeasureToDrawIndex = lo
  osmd.EngravingRules.MaxMeasureToDrawIndex = hi
}

const SVG_NS = 'http://www.w3.org/2000/svg'

/**
 * Put highlight rectangles behind the given ordinal measures (1-based) of the rendered sheet.
 * With `part`/`staff`, the matched staff gets the strong highlight and the other staves of those measures a faint one.
 */
export function highlightMeasures(
  osmd: OpenSheetMusicDisplay,
  fromMeasure: number,
  toMeasure: number,
  part: string | null,
  staff: number | null,
): number {
  const sheet = osmd.Sheet
  const instruments = sheet.Instruments
  let target: unknown = null
  if (staff !== null && instruments.length > 0) {
    const inst =
      instruments.find((i) => part !== null && (i.IdString === part || i.Name === part)) ?? instruments[0]
    target = inst.Staves[staff - 1] ?? null
  }
  let drawn = 0
  for (const column of osmd.GraphicSheet.MeasureList) {
    for (const gm of column) {
      if (!gm || !gm.parentSourceMeasure) continue
      const ordinal = gm.parentSourceMeasure.measureListIndex + 1
      if (ordinal < fromMeasure || ordinal > toMeasure) continue
      const g = gm.getSVGGElement?.()
      if (!g || !g.parentNode) continue
      let box: DOMRect
      try {
        box = g.getBBox()
      } catch {
        continue
      }
      if (box.width === 0 || box.height === 0) continue
      const strong = target === null || gm.ParentStaff === target
      const rect = document.createElementNS(SVG_NS, 'rect')
      const pad = 4
      rect.setAttribute('x', String(box.x - 1))
      rect.setAttribute('y', String(box.y - pad))
      rect.setAttribute('width', String(box.width + 2))
      rect.setAttribute('height', String(box.height + pad * 2))
      rect.setAttribute('rx', '4')
      rect.setAttribute('class', strong ? 'osmd-hl' : 'osmd-hl faint')
      g.parentNode.insertBefore(rect, g)
      drawn++
    }
  }
  return drawn
}
