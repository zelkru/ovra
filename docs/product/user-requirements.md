# User Requirements (reference user)

Requirements stated by the reference user (the maintainer, a Voicemeeter
Banana user who is not an audio engineer). They take priority over feature
breadth. Recorded 2026-12-20.

## Experience

| Id | Requirement | Status |
|---|---|---|
| UX-1 | **Voice by default** with Mixer, Advanced and Mini in a view picker. Voice hides EQ curves, dynamics knobs, insert details, bus EQ, and snapshots. | Implemented. All four views persist across restarts. |
| UX-2 | Plain language everywhere ("Hear myself", "Headphones", "Class mic (private)"). | In progress |
| UX-3 | **Voice presets** with one-line descriptions. Default for the user's microphone: "Fifine AM8 podcaster", a warm bass boost that stays clean, broadcast style but not exaggerated. | [Catalog and pickers implemented](../architecture/voice-presets.md) |
| UX-4 | **Hear myself** (self monitoring) prominent, **on by default**, with near-zero delay. The user always listens to their own voice to know the microphone is live and which one is in use. Mute must be unmistakable. | First-run routing and toggle implemented. End-to-end delay remains unverified. |
| UX-5 | **Limiter always on** for microphones, so shouting never saturates. | Enabled by default. Users can bypass it. Existing insert order is preserved. |
| UX-6 | No media player or tape deck ("click to select audio file for playback"). | Decided: never |
| UX-7 | Compact interface using the Ash palette, with a flat vector logo and no gradients. | Voice opens at 560 by 380 points. High-DPI checks remain open. |
| UX-8 | Keep audio running when the window closes. | Windows tray supports Open and Quit. Linux tray integration remains open. |

## Console layout

| Id | Requirement | Status |
|---|---|---|
| CON-1 | **Any number of outputs**, not fixed to A1 to A3. Add and remove outputs as needed. | Model supports it (up to 32 buses); add and remove in the interface is pending |
| CON-2 | Two microphones in daily use (Fifine AM8, Corsair Void Elite headset). | Supported |
| CON-3 | Separate application audio into its own channels: music (Spotify) and other apps go to a virtual cable so they have their own fader and output. Today the user does this with Voicemeeter Input, Voicemeeter AUX, and VB-CABLE. | Supported with existing cables on Windows; per-application strips (APP-1) remove the cable need |
| CON-4 | B1 and B2 as separate virtual microphones; the class application listens to B2, which stays closed unless opened deliberately. | Done (privacy buses) |
| CON-5 | Reverb for singing (TAL-Reverb-4) without Cantabile. | Hosting done; native editor window in progress |

## Delivery

| Id | Requirement | Status |
|---|---|---|
| DEL-1 | Starts automatically with Windows and works on boot without intervention. | Planned (UI-8) |
| DEL-2 | Release as an `.exe` installer and a portable build. | Windows development bundle in CI. Installer pending (REL-1). |
| DEL-3 | Full replacement: Voicemeeter can be uninstalled. | Goal of v1 |
| DEL-4 | Must not break Corsair iCUE headset presets (Voicemeeter makes them disappear). Ovra opens the headset in shared mode by default, which leaves the Windows endpoint and its effects untouched; to be verified on the reference machine. | To verify |

## Constraints

- The user may reformat the machine at any time: everything lives in Git,
  nothing important stays local.
- Work resumes from [planning/status.md](../planning/status.md) with a single
  "continue".
