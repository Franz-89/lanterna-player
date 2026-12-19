# Struttura di destinazione — revisione generale

Documento di lavoro della fase 1 (riordino senza cambi di logica). Decisioni prese da Claude il 2026-12-19 sulla base degli inventari di core, Windows, macOS, Linux e radice.

## Radice

```
core/        crate Rust condiviso (lanterna-core); shaders/ resta qui
shared/
  i18n/      traduzioni comuni (da windows-kit/i18n: 445 chiavi × 10 lingue, lette da tutte e tre le app)
windows/     app Windows (crate lanterna) + kit/ (ex windows-kit) + setup/ + installer/ + tools/ + assets/
macos/       app macOS: Package.swift, Sources/, Tests/, ffi/, tools/, i18n/ (solo chiavi proprie del Mac), Info.plist, Assets
linux/       app Linux: Cargo.toml, src/, i18n/ (solo chiavi proprie di Linux), data/, flatpak/, tools/
docs/  site/  video/  libmpv/  samples/  tools/   (invariati, salvo la pulizia della fase 1.2)
```

- `prototypes/` viene rimosso (nessun build lo usa; resta nella storia git).
- `libmpv/build-libmpv.sh` e `windows/tools/build-libmpv.sh` sono identici: ne resta uno solo in fase 2.

## Cartelle per funzionalità, uguali sulle tre piattaforme

Stessi nomi (snake_case anche in Swift) in `windows/src/`, `linux/src/` e `macos/Sources/Lanterna/`. Una cartella esiste solo se la piattaforma ha quella funzionalità.

| Cartella | Contenuto |
|---|---|
| `app/` | avvio, ciclo di vita, istanza singola, riga di comando, fine sessione, stato centrale (`App` su Windows, `Inner` + controller su Linux, `AppDelegate` + `PlayerController` sul Mac) |
| `window/` | cornice, geometria, dimensioni, schermo intero, memoria della finestra, trascinamento file |
| `video/` | pipeline di rendering, HDR, interop GPU (D3D, GL/dmabuf, Metal/GL) |
| `controls/` | barra in basso, barra in alto, barra di avanzamento con anteprime, OSD e avvisi, comparsa/scomparsa automatica |
| `panels/` | `settings/`, `about/`, `shortcuts/`, `playlist/` e il codice comune dei pannelli |
| `empty_state/` | schermata vuota e file recenti |
| `dialogs/` | conferme, apertura file, filtri |
| `menus/` | modello dei menu e loro costruzione |
| `input/` | tastiera, mouse, rotellina, mappa delle scorciatoie |
| `tracks/` | tracce audio e sottotitoli, sottotitoli esterni |
| `speech/` | trascrizione e traduzione dei sottotitoli (logica + interfaccia) |
| `view360/` | vista 360°, sguardo, bussola/sfera di orientamento, passata della sfera |
| `pip/` | picture-in-picture |
| `audio_mode/` | modalità solo audio |
| `cast/` | trasmissione su TV (logica della piattaforma + interfaccia) |
| `media_session/` | SMTC / MPRIS / Now Playing |
| `a11y/` | accessibilità (UIA / AT-SPI / AX) |
| `i18n/` | caricamento stringhe, lingua di sistema, formati |
| `theme/` | colori, misure, movimento |
| `draw/` | primitive di disegno, rasterizzazione, animazioni |
| `platform/` | log, temporizzazione, blocco sospensione, associazioni file, taskbar/dock, portali, firewall, utilità |
| `updates/` | aggiornamenti (solo Windows) |

Regole:
- Una funzionalità vive tutta nella sua cartella, logica e interfaccia insieme (`cast/` contiene anche la barra del cast).
- Il codice che estende lo stato centrale (`impl App`, `impl Inner`, extension Swift) va nella cartella della funzionalità; per permetterlo i campi e i metodi usati diventano `pub(crate)` in Rust e perdono `private`/`fileprivate` in Swift. È un cambio di visibilità, non di logica.
- I test unitari inline (`#[cfg(test)] mod tests`) passano in un file `tests.rs` accanto al modulo; i test Swift in `macos/Tests/` rispecchiano le stesse cartelle.
- File oltre ~600 righe (Swift ~400) si dividono per responsabilità, seguendo le proposte degli inventari.
- Eccezioni ammesse, da scrivere in questo documento: `windows/kit/` resta un crate a sé (lo usa anche `setup/`), quindi su Windows `draw/`, `theme/` e parte di `i18n/` stanno nel kit; `main.rs` / `main.swift` restano alla radice dei sorgenti.

## Core

```
core/src/
  lib.rs  error.rs
  common/        utilità (fs, hash)
  engine/        mpv/ e player/ (player.rs diviso)
  video360/      projection/, container/ (mp4, matroska), insta360/, dji/, horizon.rs, view360.rs
  cast/          plan/, transcode/, http/, controller/, dlna/, media, device, encoders, error
  settings/
  library/       playlist, resume, recent
  media/         formats, tracks, thumbnails
  speech/
core/tests/      common/ (repo_root, dll, wait_for, server finto), test divisi per funzionalità
```

- I vecchi percorsi pubblici restano validi con `pub use` in `lib.rs`: le app importano moduli interni (`speech::catalog`, `formats`, `settings::WindowSize`, `mpv::MpvLib`, `dji::Calibration`, `projection::level_rotation`, `playlist::natural_cmp`…). I rimandi si tolgono in fase 2, aggiornando le app.
- `release.yml` nomina `integration.rs`, `rendering.rs`, `cast_controller.rs`: va aggiornato se cambiano.

## Ordine dei passi della fase 1

1. Radice: `windows-kit/` → `windows/kit/`, `setup/` → `windows/setup/`, `installer/` → `windows/installer/`, `windows-kit/i18n/` → `shared/i18n/` (lettori: `linux/build.rs:41`, `macos/tools/gen-strings.py:194`, `macos/ffi/src/strings.rs:98`, `linux.yml`, `release.yml`), rimozione di `prototypes/`.
2. Per ogni sezione (core, Windows, macOS, Linux), dal meno rischioso al più rischioso: test inline in `tests.rs`; moduli puri nelle cartelle; divisione dei file grandi; spostamento del codice che estende lo stato centrale.
