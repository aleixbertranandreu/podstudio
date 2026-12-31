# Contributing

The most useful help right now:

- **Device reports.** Development happens on AirPods Pro 3. Tell us how your model
  behaves with the *Device report* issue form, even if everything works.
- **Windows testing.** The Windows backend compiles and passes its tests in CI, but it
  needs people running it with real headphones.
- **Translations.** Interface text is in `apps/desktop/src/lib/i18n.ts`; tray and
  notification text in `crates/podstudio-core/src/i18n.rs`. Copy the English block and
  add your language to both. Missing keys don't compile.

## Running it

See [Building](README.md#building). Close an installed PodStudio first: two copies
fight over the headphones and the control socket.

On Linux there are two programs. `podstudio app` has the headphones and the tray icon, and it's
always there, so it stays small. The window carries a web engine: `podstudio app` starts it when
someone wants to see it, and it ends by itself a while after being hidden.

You can work on the interface without headphones. `npm run dev` serves a demo, and
these query parameters put it in any state:

| | |
| --- | --- |
| `device=` | `airpods`, `airpods_open`, `airpods_pro`, `airpods_max`, `beats_fit`, `beats_buds`, `beats_studio`, `beats_solo`, `beats_wired`, `powerbeats_pro` |
| `theme=` | `light`, `dark` |
| `lang=` | `en`, `es`, `ca` |
| `view=` | `settings`, `press`, `eq`, `diagnostics` |
| State | `connected=0`, `devices=0`, `link=opening`, `link=failed`, `mic=headphones`, `other_output=1`, `platform=windows` |

## Before opening a pull request

```sh
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cd apps/desktop && npm test && npm run build
```

The equalizer has a test that needs a running PipeWire and a virtual output, so it's
ignored by default. See `sound_live` in `crates/podstudio-linux/src/sound.rs`.

Two rules that prevent real bugs:

- Never lock `LinuxPodStudioService::aap` from `snapshot`, `on_aap_state` or anything
  they call. The client reports changes while its caller holds that lock.
- Only show controls the backend supports. Add a flag to `PlatformFeatures` instead of
  showing a disabled control.

Don't add product photos, logos or other artwork from Apple or Beats. The pictures of the
headphones are renders of our own models. See [art/README.md](art/README.md).
