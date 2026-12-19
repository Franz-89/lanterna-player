# Revisione generale di Lanterna

Revisione in quattro passate, ognuna divisa per sezione: **core** (Rust comune), **shared** (risorse comuni a tutte le piattaforme), **Windows**, **macOS**, **Linux**.

- Fase 1 riordina i file senza cambiare la logica; fase 2 elimina i duplicati; fase 3 cerca bug e problemi veri; fase 4 scrive le card `docs/agent/`.
- Decisioni prese (2026-12-19):
  - cartelle alla radice: `core/`, `shared/`, `windows/`, `macos/`, `linux/`; `windows-kit/`, `setup/` e `installer/` finiscono dentro `windows/`;
  - dentro ogni piattaforma stesse sottocartelle e stessi nomi di modulo per la stessa funzionalità (Swift sul Mac, Rust su Windows e Linux, ma la mappa è la stessa);
  - il riordino parte solo dopo aver allineato i branch in `initial-development` e congelato lo sviluppo di funzionalità;
  - dopo i duplicati interni a ogni sezione, un passaggio tra piattaforme sposta nel core la logica non grafica ripetuta;
  - controlli aggiuntivi inclusi: sicurezza e licenze, parità tra piattaforme, CI/test/lint, igiene del repo.
- Regole di lavoro:
  - un PR per passo (skill `plan-step-prs`) verso `initial-development`: Claude apre il PR, lo revisiona e lo fonde (merge commit), poi passa al passo successivo senza aspettare; chiede all'utente solo ciò che non può fare da solo;
  - fasi 1 e 2: nessun cambio di comportamento; spostamenti con `git mv` per tenere la storia; ogni passo chiuso con build e test verdi e uno smoke test della piattaforma toccata;
  - Windows si verifica dalla CI (runner Windows) o sul PC Windows; Linux nella VM UTM o in CI; macOS in locale;
  - dimensione dei file: oltre ~600 righe si valuta la divisione, decidendo per coesione e non per soglia fissa;
  - lettura larga, ricerche e report ai subagenti (Codex/Sonnet/Haiku secondo le regole globali); le modifiche ai file le fanno Sonnet o il modello principale.

## Fase 0 — Preparazione

- [ ] Portare `linux-development` e `macos-development` in `initial-development` e verificare che i tre branch siano allineati
- [ ] Concordare con il lato Windows il congelamento delle funzionalità per la durata delle fasi 1-2
- [ ] CI sui PR per tutte e tre le piattaforme: build + test di core, Windows, macOS (Swift + `macos/ffi`) e Linux
- [ ] Fotografia di partenza: build e test verdi su tutte le piattaforme, numero di test per sezione, checklist di smoke test per piattaforma (apri video, play/pausa, seek, tracce, impostazioni, 360°, PiP, cast, chiusura e riapertura)

## Fase 1 — Organizzazione dei file

### 1.1 Mappa e albero di destinazione

- [x] Inventario: per ogni funzionalità, i file che la implementano in core, Windows, macOS e Linux (es. impostazioni, barra in basso, menu, input/scorciatoie, 360°, PiP, cast, sessione media SMTC/MPRIS/Now Playing, aggiornamenti, accessibilità UIA/AT-SPI/AX, stringhe, tema)
- [x] Nomi canonici di cartelle e moduli comuni alle tre piattaforme, ed elenco dei file da dividere
- [x] Albero di destinazione completo (core, shared, ogni piattaforma) scritto in `docs/plans/revisione/struttura.md`

### 1.2 Radice del repo, workspace e igiene

- [x] Spostare `windows-kit/`, `setup/` e `installer/` dentro `windows/`; creare `shared/`
- [x] Workspace Cargo: decidere se `linux/` e `macos/ffi` entrano nel workspace, aggiornare percorsi in CI, `release.yml`, script di build e Flatpak
- [x] Igiene: destino di `prototypes/`, `samples/`, `video/`, `site/` (~1600 asset), `tools/`, `libmpv/`; binari pesanti nella storia git; `.gitignore`
- Decisione sul workspace Cargo: `linux/` e `macos/ffi` restano fuori dal workspace della radice perché hanno un proprio `Cargo.lock` e aggiungerli cambierebbe la risoluzione delle dipendenze; i percorsi (CI, `release.yml`, script di build, Flatpak) sono stati aggiornati nel #148.
- Igiene: `prototypes/` è stato rimosso nel #148; `samples/` (media di prova, ignorata da git), `video/` (progetto del video promozionale), `site/`, `tools/` e `libmpv/` restano dove sono; i binari pesanti nella storia git restano, perché riscriverla richiederebbe un force push.


### 1.3 Core

- [x] Riordinare `core/` per funzionalità e dividere i file grandi (`player.rs`, `cast/transcode.rs`, `projection.rs`, `mpv.rs`, `cast/http.rs`, `cast/controller.rs`)
- [ ] Riordinare `core/tests` e `core/examples` in modo coerente: passa alla fase 2.1 (divisione di `integration.rs` insieme agli helper di test duplicati)

### 1.4 Shared

- [x] Spostare `windows-kit/i18n` in `shared/i18n` (lo leggono tutte e tre le app) e aggiornare i lettori, senza cambiare formati

### 1.5 Windows

- [x] Applicare l'albero a `windows/` e dividere i file grandi (`app.rs`, `cast.rs`, `update.rs`, `ui/settings_panel.rs`, `window.rs`, `ui/mod.rs`, `ui/bottom_bar.rs`, `uia.rs`, `setup/src/ui/window.rs`, `setup/src/lib.rs`)

### 1.6 macOS

- [x] Applicare l'albero a `macos/Sources`, `macos/Tests` e `macos/ffi` (oggi quasi tutto piatto in `Sources/Lanterna/`)

### 1.7 Linux

- [x] Applicare l'albero a `linux/src` e dividere i file grandi (`ui/mod.rs`, `ui/a11y.rs`, `window.rs`, `mpris.rs`, `video/dmabuf.rs`, `ui/settings.rs`, `controller.rs`)

### 1.8 Chiusura fase 1

- [x] Confronto finale: stessa struttura nelle tre piattaforme, eccezioni motivate (funzionalità solo di una piattaforma)
- [x] Aggiornare percorsi in README, CONTRIBUTING e `docs/*-spec.md`

## Fase 2 — Codice duplicato

- Ogni passo: report dei duplicati (funzioni, tipi, costanti, script), poi le unificazioni nello stesso PR; nessun cambio di comportamento.

### 2.1 Core

- [ ] Duplicati dentro `core/`

### 2.2 Windows

- [ ] Duplicati dentro `windows/` (app, kit, setup, installer, script PowerShell)

### 2.3 macOS

- [ ] Duplicati dentro `macos/` (Swift e `macos/ffi`)

### 2.4 Linux

- [ ] Duplicati dentro `linux/` (Rust, script, Flatpak)

### 2.5 Tra piattaforme

- [ ] Elenco della logica non grafica ripetuta in due o tre piattaforme (formattazione tempi, regole dei menu, geometria PiP, memoria finestra, lingua di sistema…) e spostamento nel core dove conviene, esposto anche via FFI al Mac
- [ ] Unica fonte per traduzioni (oggi `windows-kit/i18n`, `linux/i18n`, `Strings.swift`) e per colori/misure del tema in `shared/`, letta o generata per ogni piattaforma

## Fase 3 — Revisione del codice

- Ogni passo produce un report dei problemi (gravità, file:riga, scenario); le correzioni vanno in PR separati con un test che riproduce il problema.

### 3.1 Preparazione

- [ ] Matrice di parità: ogni funzionalità × Windows/macOS/Linux, con cosa manca o si comporta diversamente; chiavi di traduzione uguali ovunque
- [ ] Lint in CI: clippy, rustfmt, swift-format, warning trattati come errori dove possibile
- [ ] Elenco delle funzionalità da revisionare una per una, per sezione, dalla mappa della fase 1

### 3.2 Core

- [ ] Revisione per funzionalità: player e mpv, proiezione/360°, cast (piano, transcodifica, HTTP, controller), impostazioni, il resto dalla lista
- [ ] Blocchi `unsafe` e confine FFI core ↔ Swift (memoria, thread, errori)

### 3.3 Windows

- [ ] Revisione per funzionalità dalla lista (finestra e wndproc, UI, input, menu, cast e firewall, SMTC, taskbar, UIA, aggiornamenti, setup e installer)

### 3.4 macOS

- [ ] Revisione per funzionalità dalla lista (finestra, video e HDR, controlli, menu, input, 360°, PiP, Now Playing, avvio)

### 3.5 Linux

- [ ] Revisione per funzionalità dalla lista (finestra, video e dmabuf/GL, UI, input, menu, 360°, MPRIS, portali, inibizione, a11y, Flatpak)

### 3.6 Sicurezza e licenze

- [ ] Server HTTP del cast in LAN: indirizzo di ascolto, accesso ai file (path traversal), chi può collegarsi
- [ ] Aggiornamenti Windows: verifica di firma o hash del download, HTTPS, rollback
- [ ] Dipendenze: `cargo audit` / `cargo deny`, dipendenze inutilizzate o vecchie
- [ ] Licenze: libmpv/FFmpeg (LGPL) e terze parti in installer, DMG e Flatpak (avvisi, sorgenti, linking)

### 3.7 Test

- [ ] Buchi di copertura per funzionalità, test mancanti per i bug trovati

### 3.8 Correzioni

- [ ] Triage dei report con l'utente (cosa correggere, in che ordine)
- [ ] Correzioni, una per PR o per gruppo coerente

## Fase 4 — Documentazione `docs/agent/`

- Stesso formato delle card Sapiens (scopo, punti di ingresso, flusso, dati, contratti, regole, insidie, ricetta di modifica), adattato a Lanterna.

- [ ] Indice e card di architettura (sezioni, come il Mac usa il core via FFI, build e rilascio per piattaforma)
- [ ] Una card per funzionalità, con le parti core/Windows/macOS/Linux nella stessa card
- [ ] Card per ciò che esiste su una sola piattaforma (installer e aggiornamenti Windows, DMG, Flatpak)
- [ ] Card della matrice di parità, utile anche per il sito
- [ ] Decidere il rapporto tra card e `docs/*-spec.md` (cosa resta nelle spec, cosa passa alle card)
- [ ] `AGENTS.md` / `CLAUDE.md` di Lanterna che rimandano alle card, con la regola di aggiornarle a ogni modifica di codice

## Fase 5 — Aggiornamento del sito

- Il sito (`site/`) racconta tutte le funzionalità e offre le ultime release di Windows, macOS e Linux. Deve essere esteso e spiegare molto, soprattutto ciò che VLC non fa o dove Lanterna si distingue (formati 360° Insta360 e DJI, livellamento dell'orizzonte, cast con transcodifica, sottotitoli trascritti e tradotti in locale, ripresa e memoria della finestra…).
- La maggior parte delle informazioni resta in home, senza appesantirla; pagine nuove solo dove servono (es. dettagli 360°, formati supportati, cast, confronto).
- Lavoro di interfaccia: si usa la skill `design-taste-frontend`; si parte dalle card `docs/agent/` e dalla matrice di parità della fase 4; si tiene conto di `docs/plans/sito-plan.md`.

- [ ] Elenco completo delle funzionalità e dei punti di forza rispetto a VLC, dalle card e dalla matrice di parità (con verifica su VLC di cosa davvero non fa)
- [ ] Struttura del sito: cosa va in home (sezioni compatte, rimandi) e quali pagine nuove servono
- [ ] Download: ultime release di Windows, macOS e Linux, collegate alle release GitHub e aggiornate in automatico dove possibile
- [ ] Contenuti e pagine: testi, immagini e video delle funzionalità, formati supportati (Insta360, DJI…), requisiti per piattaforma
- [ ] Verifica nel browser (desktop e mobile), traduzioni del sito se previste, pubblicazione
