import type { DurationName } from './music'

export interface Example {
  label: string
  hint: string
  notes: { midi: number | null; value: DurationName; dotted?: boolean }[]
}

const q = (midi: number | null, value: DurationName = 'quarter', dotted = false) => ({ midi, value, dotted })

export const EXAMPLES: Example[] = [
  {
    label: 'Twinkle',
    hint: 'Twinkle Twinkle Little Star, in C',
    notes: [q(60), q(60), q(67), q(67), q(69), q(69), q(67, 'half')],
  },
  {
    label: 'Happy Birthday (in D)',
    hint: 'Happy Birthday a step higher than usual — use “Relative match”',
    notes: [q(69, 'eighth', true), q(69, 'sixteenth'), q(71), q(69), q(74), q(73, 'half')],
  },
  {
    label: 'Entertainer',
    hint: 'The Entertainer opening, with a rest',
    notes: [q(74, 'sixteenth'), q(75, 'sixteenth'), q(76, 'sixteenth'), q(84, 'eighth'), q(76, 'sixteenth'), q(84, 'eighth'), q(76, 'sixteenth'), q(84, 'quarter', true), q(null, 'sixteenth')],
  },
]
