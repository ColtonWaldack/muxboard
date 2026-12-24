// The sounds that say an agent needs you. They are made here, note by note, so there are no
// audio files.

/** Times are in seconds. A note starts `at`, glides from `hz` to `to`, and is gone after `fade`. */
type Note = { at?: number; hz: number; to?: number; fade: number; loud: number; wave?: OscillatorType };

/** The names are those of `Sound` in crates/core/src/config.rs. */
export const NOTES = {
  chime: [{ hz: 659, fade: 0.6, loud: 0.3 }, { at: 0.13, hz: 988, fade: 1, loud: 0.3 }],
  bell: [{ hz: 880, fade: 1.6, loud: 0.28 }, { hz: 2429, fade: 0.9, loud: 0.12 }, { hz: 4752, fade: 0.4, loud: 0.05 }],
  ping: [{ hz: 1319, fade: 0.7, loud: 0.36 }, { hz: 2637, fade: 0.3, loud: 0.08 }],
  marimba: [
    { hz: 523, fade: 0.35, loud: 0.35 }, { hz: 2093, fade: 0.07, loud: 0.1 },
    { at: 0.12, hz: 659, fade: 0.35, loud: 0.35 }, { at: 0.12, hz: 2637, fade: 0.07, loud: 0.1 },
    { at: 0.24, hz: 784, fade: 0.5, loud: 0.35 }, { at: 0.24, hz: 3136, fade: 0.07, loud: 0.1 },
  ],
  pluck: [{ hz: 392, fade: 0.5, loud: 0.4, wave: "triangle" }, { at: 0.15, hz: 587, fade: 0.7, loud: 0.4, wave: "triangle" }],
  knock: [
    { hz: 420, to: 150, fade: 0.09, loud: 0.85, wave: "triangle" }, { at: 0.17, hz: 420, to: 150, fade: 0.12, loud: 0.85, wave: "triangle" },
  ],
  pop: [{ hz: 300, to: 1100, fade: 0.18, loud: 0.85 }],
  rise: [
    { hz: 440, fade: 0.3, loud: 0.33, wave: "triangle" }, { at: 0.08, hz: 554, fade: 0.3, loud: 0.33, wave: "triangle" },
    { at: 0.16, hz: 659, fade: 0.3, loud: 0.33, wave: "triangle" }, { at: 0.24, hz: 880, fade: 0.7, loud: 0.4, wave: "triangle" },
  ],
} satisfies Record<string, Note[]>;

type Own = keyof typeof NOTES;
/** `system` is the sound that desktop notifications have. */
export type Sound = "none" | "system" | Own;

/** Puts the notes of a sound on a timeline. Returns how many seconds they take. */
export function compose(audio: BaseAudioContext, sound: Own): number {
  const notes: Note[] = NOTES[sound];
  for (const { at = 0, hz, to = hz, fade, loud, wave = "sine" } of notes) {
    const start = audio.currentTime + at;
    const tone = new OscillatorNode(audio, { type: wave, frequency: hz });
    tone.frequency.setValueAtTime(hz, start);
    tone.frequency.exponentialRampToValueAtTime(to, start + fade);
    const volume = new GainNode(audio, { gain: 0 });
    volume.gain.setValueAtTime(0, start);
    volume.gain.linearRampToValueAtTime(loud, start + 0.005); // A sudden start would crackle.
    volume.gain.exponentialRampToValueAtTime(0.0001, start + fade);
    tone.connect(volume).connect(audio.destination);
    tone.start(start);
    tone.stop(start + fade);
  }
  return Math.max(...notes.map(({ at = 0, fade }) => at + fade));
}

let last: { sound: Sound; at: number; end(): void } | undefined;

/** Plays a sound, if it is one of these. */
export function play(sound: Sound): void {
  if (sound === "none" || sound === "system") return;
  const at = performance.now();
  if (last?.sound === sound && at - last.at < 400) return; // Several agents can finish at once.
  last?.end();
  const audio = new AudioContext();
  const end = (): void => void (audio.state !== "closed" && audio.close());
  last = { sound, at, end };
  // Speakers can take a moment to wake up. They are not kept busy for longer than that.
  setTimeout(end, (compose(audio, sound) + 2) * 1000);
}
