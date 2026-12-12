# ScoutDeck (UniMusic-RS) Design Direction

Dial: ENERGY 2 / RHYTHM 2 / MOTION 2

## Identity & Mood
- **Product:** Desktop and mobile hybrid music player (VK Music + YouTube Music + offline Opus cache) with a hardware-inspired turntable/studio deck.
- **Visual Language:** Warm Obsidian studio hardware (`#090a0f` base, `#e5a95c` warm gold accent, `#f4f6fb` primary text, `#8f96ad` secondary text) with user-selectable theme modes (`obsidian`, `retro`, `cyber-deck`, `minimal-zen`, `minecraft`).
- **Typography:** `Inter` / `Noto Sans` for clean UI readability; `ui-monospace` (`JetBrains Mono`, `Fira Code`) reserved for `retro` theme and tabular timecodes.

## Hierarchy & Layout Principles
- **Focal Point:** The active track and right-hand turntable deck (vinyl / spectrum / lyrics stage) anchor the workspace.
- **Palette Cap:** 2 neutral base layers (`--bg-base`, `--panel-bg`), 1 warm accent (`--accent`), plus semantic source badges (`--vk`, `--yt`).
- **Motion:** Purposeful feedback (vinyl rotation tied to playback state, hover/press transitions, spectrum bars) and full `prefers-reduced-motion: reduce` support.
- **Accessibility:** WCAG AA contrast (`>= 4.5:1` normal text, `>= 3:1` non-text), visible `:focus-visible` rings, Escape-closable dialogs, and responsive reflow down to mobile viewports.
