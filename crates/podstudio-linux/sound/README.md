# Spatial Audio

`plugin.rs` is what PipeWire runs. What it does with the sound is in `crates/podstudio-dsp`,
shared with Windows, along with `ears.bin`: how each direction sounds at an ear. `ears.py` makes
that one from MIT's measurements:

> Bill Gardner and Keith Martin, *HRTF Measurements of a KEMAR Dummy-Head Microphone*, MIT Media
> Lab, 1994. Copyright 1994 by the MIT Media Laboratory. It is provided free with no restrictions
> on use, provided the authors are cited when the data is used in any research or commercial
> application.

They are at <https://sound.media.mit.edu/resources/KEMAR.html>, and in the format `ears.py` reads,
at <https://sofacoustics.org/data/database/mit/>.
