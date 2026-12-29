# Built-in sounds

These original effects were generated for Lohko with OpenAI Sound. The engine embeds the Ogg Vorbis files and opens each on first use. All are 32 kHz. The longer stereo recordings overlap their ends with an equal-power crossfade. The spatial mixer folds a positioned sound down to mono before placing it.

| Source recording | Edits and use |
|---|---|
| Woodland songbirds | High-pass filter and noise reduction, loop for birds |
| Breeze through trees, crickets, lake shore | Separate wind, insects and water loops |
| Burning logs | Soft compression for the loud pops, loop for fire |
| Wooden crate, stones, steel pipe | Two trimmed impacts from each recording |
| Boots on dry ground | Two earth steps and a low-pass filtered thud for soft surfaces |
| Crate sliding on stone | Two short scrapes with soft edges for overlapping playback |
| Object falling into water | Single splash with its natural trailing drops |

The clip names and cache are in `app/src/sounds/bank.rs`. Its test decodes every clip through the mixer and checks the peak. The app tests cover placement, contact timing, weather and multiplayer delivery.
