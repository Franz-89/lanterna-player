# Lanterna — piano di lavoro

- Obiettivo: lettore video desktop veloce e curato, sopra libmpv, con le funzioni che servono alla maggior parte delle persone.
- Architettura (opzione B): nucleo comune in Rust + interfaccia nativa per ogni sistema (Windows, poi macOS in Swift + AppKit, poi Linux in Rust + GTK4, vedi fase 6).
- Priorità: qualità del programma (avvio, primo fotogramma, fluidità, HDR) prima della comodità di sviluppo.
- Ambiente Windows verificato il 2026-12-16: Rust 1.100 (MSVC), Visual Studio Build Tools 2026, Windows SDK 10.0.26100. Mancano: .NET SDK, libmpv, uno strumento per estrarre archivi `.7z`.

## Fase 0 — Preparazione

- [x] Scegliere il nome: Lanterna
- [x] Creare cartella, repository git, README e `.gitignore`
- [x] Scaricare la build di sviluppo di libmpv per Windows x86_64 in `vendor/` (shinchiro 2026-12-10; solo import lib MinGW, quindi la DLL si carica a runtime)
- [x] Installare il .NET SDK (serve solo al prototipo WinUI 3) e 7-Zip
- [x] Preparare i file di prova in `samples/` (generati con ffmpeg): H.264 1080p, HEVC 10 bit HDR10 4K, MKV con sottotitoli ASS e due tracce audio, file troncato

## Fase 1 — Prototipi Windows

- Scopo: scegliere la tecnologia dell'interfaccia Windows misurando, non a intuito.
- In entrambi i prototipi mpv disegna in una finestra nativa sua (Direct3D 11, `vo=gpu-next`) e i controlli stanno in un livello trasparente sopra.

### 1.1 Prototipo Win32 + DirectComposition (Rust)

- [x] Finestra Win32 con mpv in finestra figlia (contenitore `WS_DISABLED`, così mouse e tastiera arrivano alla finestra principale)
- [x] Barra dei controlli sovrapposta con DirectComposition (`CreateTargetForHwnd` topmost + Direct2D) e dissolvenza
- [x] Apertura del file passato da riga di comando (doppio clic)
- [x] Schermo intero senza tremolii visibili
- [x] Ridimensionamento della finestra (provato con trascinamento reale; i fotogrammi intermedi non sono stati catturati)
- [x] Clic sulla barra (avanzamento, play) e scorciatoie da tastiera, provati con input reale
- [x] Corretto: la barra a volte non ricompariva dopo essersi nascosta (rimosso il trucco `SetCursorPos`, cursore nascosto via `WM_SETCURSOR`, controllo di sicurezza sulla posizione del mouse); test di regressione in `prototypes/win32-rs/tools/verify.ps1`

### 1.2 Prototipo WinUI 3 (C#)

- [x] Finestra WinUI 3 con mpv in finestra figlia (in fondo allo z-order, XAML sopra con backdrop trasparente personalizzato)
- [x] Stessa barra dei controlli sovrapposta, tastiera e doppio clic funzionanti
- [x] Apertura da riga di comando e schermo intero (z-order da riaffermare a ogni `WM_SIZE`)
- [x] Ridimensionamento dal vivo senza tremolii (`windows/tools/check-resize.ps1`: catture a ~50 fps della sola finestra, nessun fotogramma bianco, nero o rovinato; in riproduzione il video segue il bordo con circa un fotogramma di ritardo, al massimo 24 px a 1000 px/s)

### 1.3 Misure e scelta

- [x] Misurare il tempo dal lancio al primo fotogramma per entrambi i prototipi (2026-12-16, esecuzioni alternate e in sequenza)
- [x] Verificare file danneggiato e uso di memoria
- Schermo di sviluppo: HDR supportato (fino a 1499 nit) ma HDR di Windows disattivato. In SDR il video HDR10 viene convertito correttamente (curva PQ e tone mapping di libplacebo, uscita P709 a 8 bit).
- [x] Verificare l'uscita HDR con l'HDR di Windows attivo (catena di uscita in BT.2020/PQ)
- Prova del 2026-12-17 con `windows/tools/check-hdr.ps1` (accende l'HDR, prova, lo rimette com'era): con l'HDR di Windows attivo mpv passa da solo la swapchain a R10G10B10A2 in `RGB_FULL_G2084_NONE_P2020` (PQ/BT.2020), sia per il video HDR10 sia per quello SDR. L'HDR10 viene adattato ai 1499 nit dello schermo, non convertito in SDR. `target-colorspace-hint` esplicito non cambia nulla (il valore predefinito basta). Da guardare a occhio: la luminosità del video SDR con l'HDR attivo (misurato subito dopo, vedi sotto).
- Misura a schermo del 2026-12-17 (`windows/tools/check-sdr-white.ps1`, cattura DXGI in scRGB lineare, bianco SDR di Windows 240 nit): con l'HDR attivo il bianco di un video SDR in Lanterna è a 238 nit contro 240 di una finestra SDR normale (−0,8%), quindi mpv segue già il cursore di Windows. I grigi medi e scuri sono un po' più scuri (75% −3,5%, 50% −8,4%, 25% −21%) perché mpv applica la curva video BT.1886 invece della curva sRGB del desktop: è il comportamento standard, lasciato così. Con l'HDR spento coincidono entro lo 0,1%. Il collegamento con lo schermo è a 8 bit (DXGI: "3840x2160 @ 8 bits"), per questo libplacebo usa il dithering a 8 bit sulla swapchain a 10 bit. `hdr-reference-white` regola il bianco SDR se un giorno servisse.
- [x] Scegliere la tecnologia Windows e annotare qui la decisione con i numeri

- Misure (ms dalla creazione del processo, mediana di 7 esecuzioni dopo la prima):

| Prototipo | File | Finestra | File caricato | Primo fotogramma |
|---|---|---|---|---|
| Win32 + DComp (Rust) | H.264 1080p | 50 | 161 | 433 |
| WinUI 3 AOT (C#) | H.264 1080p | 100 | 193 | 522 |
| Win32 + DComp (Rust) | HEVC 10 bit HDR 4K | 66 | 156 | 590 |
| WinUI 3 AOT (C#) | HEVC 10 bit HDR 4K | 102 | 168 | 606 |

- Dimensioni: Win32 exe 236 KB; WinUI 3 cartella di pubblicazione 265 MB (exe 4,9 MB, runtime WinAppSDK incluso). libmpv da sola pesa 123 MB in entrambi.
- Tra file caricato e primo fotogramma passano 250–450 ms spesi da mpv (inizializzazione di gpu-next e compilazione degli shader): è lì il margine maggiore, per entrambe le tecnologie.
- Decisione: interfaccia Windows in **Rust con Win32 + DirectComposition**. È più veloce (finestra in metà tempo, primo fotogramma ~90 ms prima sul 1080p), molto più leggera e usa lo stesso linguaggio del nucleo. WinUI 3 funziona ma richiede trucchi fragili (backdrop trasparente, z-order, cursore). Il prezzo: i controlli vanno disegnati a mano, compresi DPI e accessibilità (UI Automation).
- Prototipi in `prototypes/` (da non riusare come codice di produzione).

### 1.4 Ottimizzazioni da provare subito

- [x] Cache degli shader di mpv: primo fotogramma da ~385 a ~208 ms (1080p) e da ~533 a ~190 ms (4K HDR) con la cache calda. mpv non crea la cartella da solo: la crea il programma. Attiva di default nel prototipo e nel nucleo
- [x] Confronto `vo=gpu` / `vo=gpu-next`: nessuna differenza con la cache attiva, resta `gpu-next`. `hwdec=d3d11va`, `d3d11-flip=no` e `video-sync` non cambiano oltre il rumore di misura; `hwdec=no` è nettamente peggiore sul 4K
- [x] Criterio di scelta dei sottotitoli: spostato nel nucleo (modulo `tracks`, lingue preferite)
- Primo avvio a cache vuota resta ~420–490 ms: è il costo di compilazione degli shader, una sola volta per scheda video/driver.

## Fase 2 — Nucleo Rust (`core/`)

- Specifica completa in [docs/core-spec.md](../core-spec.md). Dipendenze in `core/.cargo-home/vendor` (non versionate): per compilare offline usare `CARGO_HOME=core/.cargo-home`.

- [x] Crate libreria con il controllo di libmpv (apertura, riproduzione, eventi, proprietà)
- [x] Tracce audio e sottotitoli, velocità, capitoli, screenshot
- [x] Scelta automatica delle tracce in base alle lingue preferite (risolve il problema dei sottotitoli senza flag "default")
- [x] Ripresa dal punto in cui si era rimasti
- [x] Playlist automatica dei file della cartella
- [x] Caricamento automatico dei sottotitoli esterni
- [x] Impostazioni (file TOML nella cartella utente)
- [x] Lingue predefinite di audio e sottotitoli prese dalla lingua di Windows al primo avvio (`["it", "en"]` su Windows in italiano)
- [x] Miniature di anteprima per la barra di avanzamento (seconda istanza mpv con `vo=image`, 0,15–0,5 s per miniatura)
- [x] Provare il nucleo con il rendering vero (`wid` + `gpu-next` + d3d11): `core/tests/rendering.rs` (1080p e 4K HDR10 con d3d11va, 0–1 fotogrammi persi, pausa/salti/fotogramma per fotogramma, 360° con lo shader, rilascio della finestra in ~0,2 s)
- [ ] Binding UniFFI per Swift (Windows usa il nucleo direttamente in Rust)
- [x] Test automatici del nucleo (28 unitari + 17 di integrazione con libmpv vera, clippy senza avvisi)

## Fase 3 — Interfaccia Windows completa (`windows/`)

- Specifica in [docs/windows-app-spec.md](../windows-app-spec.md).

### 3.A Base dell'app

- [x] Workspace Cargo alla radice (`core` + `windows`) e crate `lanterna` con manifest, icona e copia di libmpv
- [x] Avvio rapido: libmpv caricata in parallelo, finestra nera senza lampi, barra del titolo scura; tempi non peggiori del prototipo
- [x] Strato UI su DirectComposition (pannelli, widget, animazioni solo quando servono, icone da font di sistema)
- [x] Finestra principale e controlli definitivi: barra inferiore, barra superiore col titolo, OSD, simbolo play/pausa centrale
- [x] Barra di avanzamento con capitoli, tooltip del tempo e miniatura di anteprima
- [x] Scala DPI per monitor (verificata al 150%)
- [x] Verificare altre scale DPI e lo spostamento tra monitor con DPI diversi (96, 120, 144, 192 DPI e `WM_DPICHANGED` simulato: tutto proporzionato e nitido; con il pannello impostazioni aperto la barra ora si restringe nello spazio libero)
- [x] Scorciatoie da tastiera e rotella del mouse (tabella nella specifica)
- [x] Schermata vuota, apertura file (Ctrl+O) e trascinamento dei file
- [x] Spostamento della finestra trascinando il video; dimensioni e volume ricordati
- [x] Verifica con input reale, catture e misure di avvio
- Misure 2026-12-16 (mediana di 7, cache calda): app 226 ms (1080p) e 290 ms (4K HDR) al primo fotogramma, prototipo 235 e 252 ms. Il 4K è ~40 ms più lento: da indagare in 3.B.
- Scale DPI e cambio di monitor verificati più sotto.

- [x] Trascinamento reale di un file (OLE, CF_HDROP, `windows/tools/check-drop.ps1`): funziona nella schermata vuota e sopra un video in riproduzione

### 3.B Integrazioni Windows e menu

- [x] Menu contestuale nativo scuro (tracce, sottotitoli, velocità, rapporto d'aspetto, sempre in primo piano)
- [x] Istanza singola: il doppio clic su un altro file lo apre nella finestra esistente
- [x] Tasti multimediali e pannello "in riproduzione" di Windows (SMTC)
- [x] Pulsanti nell'anteprima della barra delle applicazioni (funzionano; aspetto delle icone non verificato a occhio)
- [x] Progresso della riproduzione sul pulsante della barra delle applicazioni (verde in riproduzione, giallo in pausa, niente senza durata; aggiornato al massimo ogni 500 ms)
- [ ] Guardare le icone dei pulsanti nell'anteprima e il progresso sul pulsante (su questo PC la barra delle applicazioni è nascosta; script pronto: `windows/tools/check-taskbar.ps1`)
- [x] Picture-in-Picture (finestra sempre in primo piano, tasto I)
- [x] Pannello delle impostazioni essenziali (Ctrl+,)
- [x] Accessibilità dei controlli disegnati a mano (UI Automation, verificata con `windows/tools/verify-uia.ps1`)
- [x] Messaggio di errore visibile 4 s
- [x] Nucleo: applicare le impostazioni senza riavviare (`Player::update_settings`; la lingua audio vale dal video successivo)
- [x] Nucleo: aggiornare l'elenco delle tracce dopo il caricamento di un sottotitolo esterno (`on_tracks_changed`)
- [x] Nucleo: tracce scelte nell'hook `on_preloaded` di mpv, ripresa con `start=` al caricamento (niente salto dopo), avviso immediato all'interfaccia
- [x] Nucleo: sottotitoli sopra la barra dei controlli (`Player::set_subtitle_bottom_inset`, la funzione di Windows: sposta `sub-pos` di mpv; i cartelli ASS posizionati con `\pos` restano fermi; la funzione solo-Mac `set_subtitle_bottom_reserve` è stata tolta al passo 27)
- [ ] Sottotitoli sopra la barra: chiamare `Player::set_subtitle_bottom_inset(inset_px, altezza_finestra_px)` quando la barra appare o scompare (seguendo la sua animazione) e al ridimensionamento; inset = altezza della barra + margine inferiore + un piccolo spazio, in pixel di backing, `nil` quando è nascosta
- [x] Nome dell'app nel pannello "in riproduzione" (AppUserModelID `Lanterna.Player` nel programma e nel collegamento)
- [x] Ridotto il ritardo sul 4K HDR rispetto al prototipo da ~43 a ~12 ms
- [x] Scarto d'avvio rispetto al prototipo: con la libmpv LGPL l'app è a 180 ms (1080p) e 185 ms (4K HDR) contro 172 e 178 del prototipo; i 7–10 ms vengono dalla finestra che si adatta alla dimensione del video (senza adattamento 164 contro 168), non dall'interfaccia. Lasciato così: è una funzione
- [x] Sottotitoli sopra la barra dei controlli quando è visibile (`sub-pos`, sposta anche gli ASS), tornano giù quando sparisce; `windows/tools/check-subs.ps1`

- [x] Aspetto ispirato a Liquid Glass (GPT-6.3 Astra): vetro traslucido a strati, riflessi sui bordi, ombre pre-calcolate, capsule, accento ambra; nessuna sfocatura del video (impossibile senza copiare i fotogrammi); avvio invariato (1080p 209 ms contro 203 del prototipo, 4K 236 contro 218)

### 3.D Video a 360°

- Richiesta del 2026-12-16. Riconoscimento e disegno nel nucleo (condivisi con macOS), interazione nelle interfacce.
- Disegno sulla GPU con uno shader GLSL di mpv (equirettangolare → prospettica), parametri aggiornati dal vivo; niente filtro `v360` su CPU.

- [x] Nucleo: riconoscere i metadati sferici (MP4 `sv3d`/`st3d`, MKV Projection/StereoMode, Google XMP) e la disposizione stereo
- [x] Nucleo: shader di proiezione, stato della vista (direzione, inclinazione, campo visivo) e API per cambiarla; attivazione manuale per i file senza metadati
- [x] Video di prova a 360° (equirettangolare, mono e sopra-sotto) generati da `tools/make-samples.sh`, con metadati
- [x] Windows: trascinamento per guardarsi intorno con inerzia, Ctrl+rotella e Ctrl+più/meno per lo zoom (la rotella resta il volume), Ctrl+frecce, R per ripristinare, bussola, voce di menu, accessibilità
- [x] Verifica: fluidità del trascinamento a 4K (0 fotogrammi persi in 3 s di trascinamento), tempi di avvio invariati per i video normali (197 contro 196 ms)
- [x] Indagare il blocco del lettore quando un client di accessibilità legge il menu contestuale: non si riproduce (lettore sempre reattivo, anche con eventi UIA sottoscritti); il menu nativo è letto correttamente via MSAA (11 voci), il client UIA gestito di .NET lo vede solo come riquadro vuoto

### 3.C Distribuzione

- Scelta: Inno Setup 6, installazione per utente senza permessi di amministratore (`%LOCALAPPDATA%\Programs\Lanterna`), come l'installer utente di VS Code. Firma del codice rimandata: serve un certificato a pagamento.

- [x] Script Inno Setup in `installer/` con compressione LZMA2, versione presa da `windows/Cargo.toml`, icona e informazioni sul programma (installer da 34,7 MB)
- [x] Collegamento nel menu Start con AppUserModelID `Lanterna.Player`, impostato anche dal programma (nome giusto nel pannello "in riproduzione")
- [x] Registrazione come lettore video (ProgID, `Applications\lanterna.exe`, `RegisteredApplications`, "Apri con") senza cambiare le app predefinite dell'utente (verificato: UserChoice invariato)
- [x] Disinstallazione pulita (file e chiavi di registro; impostazioni utente conservate a scelta)
- [x] Script di build dell'installer (`installer/build.ps1`) e versione nelle proprietà del file
- [x] Prova automatica (`installer/test-install.ps1`): installazione, avvio con il comando registrato, aggiornamento sopra l'app in esecuzione, disinstallazione
- [x] Provare la procedura guidata interattiva (testi, collegamento sul desktop, "Avvia Lanterna", domanda sui dati alla disinstallazione con Sì e No)
- [x] Firma opzionale in `installer/build.ps1` (`-CertThumbprint` o `-PfxPath`; firma programma, setup e disinstallazione con marca temporale), provata con un certificato temporaneo
- [ ] Acquistare un certificato di firma del codice e firmare la prima versione pubblica

## Fase 4 — Interfaccia macOS (`macos/`)

- Richiede il Mac per compilare e provare.
- Si sviluppa in parallelo su un ramo dedicato, partendo da `initial-development`; il lavoro Windows continua sul suo ramo. Il nucleo `core/` è condiviso: le modifiche al nucleo fatte su un ramo vanno portate sull'altro.
- Prima di iniziare: setup macOS nel README (Rust, ffmpeg, `brew install mpv`, `bash tools/make-samples.sh`, `cargo test -p lanterna-core`).
- Prerequisito dalla fase 2: binding UniFFI per Swift. Si fanno in 4.A dentro `macos/ffi/`, una crate separata che avvolge il nucleo senza modificarlo.
- Specifica in [docs/macos-app-spec.md](../macos-app-spec.md). Stessa disposizione e stesse funzioni di Windows. Cornice e integrazione di sistema da Mac (semafori, barra dei menu, schermo intero nativo); dentro la finestra la stessa grafica di Windows (colori, forme, misure, animazioni, lanterna ambra), per riconoscere l'app su entrambi i sistemi (scelto il 2026-12-16).
- Ramo `macos-development`; ogni passo ha un suo ramo `macos-development-stepN-…` e una PR verso `macos-development`. Gli aggiornamenti di `initial-development` vengono uniti con un merge (mai rebase).
- Ambiente Mac verificato il 2026-12-16: macOS 27.2 su Apple Silicon, Xcode con Swift 6.4, Rust 1.100 (rustup di Homebrew, `/opt/homebrew/opt/rustup/bin` nel PATH), mpv 0.42 di Homebrew con `macvk`. Il nucleo passa tutti i test sul Mac (29 unitari + 20 di integrazione).
- Tutto il codice Mac sta in `macos/`: niente modifiche a `core/`, al `Cargo.toml` o al `Cargo.lock` della radice, salvo necessità (da segnalare nella PR).

### 4.0 Prototipo del video e scelta

- [x] Prototipo in `prototypes/macos-video/` (Swift + AppKit, libmpv chiamata direttamente): video con `wid` + `gpu-next` + `macvk` e, a confronto, l'API di rendering OpenGL in un `CAOpenGLLayer`
- [x] Misurare finestra visibile, file caricato e primo fotogramma (H.264 1080p e HEVC 4K HDR, prima esecuzione e mediana di 7 a cache calda)
- [x] Verificare una barra sfocata (`NSVisualEffectView`) sopra il video, il ridimensionamento e lo schermo intero nativo
- [x] Verificare l'uscita HDR sullo schermo del Mac
- [x] Scegliere la strada e annotare qui la decisione con i numeri

- Misure (2026-12-16, ms dall'avvio del processo, `tools/measure.sh`; prima esecuzione a cache vuota, poi mediana di 7 a cache calda; modalità alternate). Riferimento Windows (app): primo fotogramma a cache calda 226 ms (1080p) e 290 ms (4K HDR).

| Modalità | File | Esecuzione | Finestra | File caricato | Primo fotogramma |
|---|---|---|---|---|---|
| `wid` | H.264 1080p | prima | 155 | 182 | 373 |
| `wid` | H.264 1080p | mediana | 157 | 180 | 349 |
| `render` | H.264 1080p | prima | 149 | 193 | 354 |
| `render` | H.264 1080p | mediana | 144 | 175 | 338 |
| `wid` | HEVC 10 bit HDR 4K | prima | 152 | 174 | 409 |
| `wid` | HEVC 10 bit HDR 4K | mediana | 142 | 163 | 282 |
| `render` | HEVC 10 bit HDR 4K | prima | 142 | 172 | 280 |
| `render` | HEVC 10 bit HDR 4K | mediana | 134 | 163 | 275 |

- Mac con Apple Silicon, macOS 27.2, mpv 0.42 di Homebrew. La cache degli shader pesa poco: la prima esecuzione è di poco più lenta (a Windows costava +200 ms). Con `ao=null` il primo fotogramma 1080p in `render` scende da ~350 a ~300 ms: l'apertura di CoreAudio costa ~50 ms.
- Primo fotogramma: in `wid` è il primo `PLAYBACK_RESTART` dopo `FILE_LOADED` (come su Windows); in `render` è la prima chiamata di `mpv_render_context_render` che ha disegnato un fotogramma nuovo, dopo `glFlush`.
- **`wid` non incorpora il video**: mpv 0.42 su macOS ignora l'opzione `wid` (con `macvk` e con `cocoa`) e apre una finestra propria "<file> - mpv" (960x540); nella nostra vista non compare nessuna sottovista né sottolivello. I tempi `wid` sono quindi quelli di una finestra separata e il criterio "barra sfocata sopra il video" non è verificabile: la nostra finestra resta nera sotto la barra.
- `render` (OpenGL in `CAOpenGLLayer`): la barra `NSVisualEffectView` (`.hudWindow`, `.withinWindow`) sfoca davvero il video sotto; ridimensionamento in tempo reale (120 passi in 2 s) e schermo intero nativo (dentro e fuori) senza fotogrammi neri, stiramenti né arresti. Avvisi: API OpenGL deprecate (avvisi di compilazione) e un errore di mpv `INVALID_FRAMEBUFFER_OPERATION` alla creazione della prima texture, senza effetto visibile.
- Input: `hitTest` al centro della finestra restituisce la vista radice e sulla barra il pulsante; con eventi iniettati in `NSWindow.sendEvent` clic e tasto arrivano alla vista radice e alla finestra, mai a mpv (il primo clic su finestra non attiva può essere assorbito). I clic reali con CGEvent non sono stati provati: manca il permesso Accessibilità.
- HDR: schermo con `maximumPotentialExtendedDynamicRangeColorComponentValue` = 16 (`maximumExtendedDynamicRangeColorComponentValue` = 1,2 a riposo). In `wid` il campione 4K è PQ/BT.2020 e con `target-colorspace-hint=yes` mpv emette PQ/BT.2020 (EDR) nella sua finestra; senza, tone mapping a SDR (gamma 2.2/BT.709). Non verificato a occhio che l'EDR si accenda. In `render` (OpenGL 8 bit) l'uscita è solo SDR con tone mapping.
- File troncato (`truncated.mp4`): nessun arresto, evento `END_FILE` con errore -17 (formato non riconosciuto) in entrambe le modalità.
- Proposta del prototipo: API di rendering, per i motivi sopra.
- **Decisione (2026-12-16): API di rendering OpenGL in un `CAOpenGLLayer`** (la stessa strada di IINA). Nel sorgente di mpv (`mpv-player/mpv`) `wid` è gestito solo su X11, Windows e Android: su macOS non esiste un altro modo per mettere il video dentro la nostra finestra.
- Tempi: il prototipo collega libmpv al lancio, quindi il sistema carica libmpv e tutte le sue librerie prima di `main`; per questo la finestra compare a ~140 ms (Windows ~50 ms). Nell'app libmpv si carica in parallelo, dopo che la finestra è partita: l'obiettivo di 4.A resta il primo fotogramma nella fascia di Windows, da misurare lì, provando anche ad aprire l'audio senza bloccare il primo fotogramma.
- HDR: con OpenGL a 8 bit no; da provare in 4.B un `CAOpenGLLayer` con pixel a 16 bit in virgola mobile e contenuto EDR (`wantsExtendedDynamicRangeContent`), come fa IINA.
- Conseguenza: serve una modifica del nucleo (contesto di rendering di mpv), primo passo di 4.A, in una PR a sé da portare anche sul ramo Windows.

### 4.A Base dell'app

- [x] Nucleo: contesto di rendering OpenGL di mpv (`mpv_render_context`) in `core/src/mpv.rs` e modalità "render" del `Player` (`vo=libmpv`), indipendente dalla piattaforma e coperta da test; PR separata, da unire anche in `initial-development`
- [x] Crate `macos/ffi` (`lanterna-ffi`) con i binding UniFFI del nucleo, test Rust e generazione del codice Swift
- [x] Pacchetto Swift e `macos/build.sh` che produce `Lanterna.app`; una prova Swift apre un campione tramite il ponte
- [x] Avvio rapido: libmpv caricata in parallelo, finestra nera senza lampi, `--measure`; tempi nella stessa fascia di Windows
- Tempi misurati con il passo 4.A (release, mediana di 7 a cache calda; finestra / file caricato / primo fotogramma): H.264 1080p 177 / 182 / 360 ms, HEVC 4K HDR 172 / 177 / 291 ms (Windows: primo fotogramma 226 / 290 ms). Da ridurre nel passo di avvio rapido: il tempo tra file caricato e primo fotogramma (~170 ms con H.264).
- Avvio rapido (passo 5 della fase 4, release, mediana di 7 a cache calda; finestra / file caricato / primo fotogramma): H.264 1080p 180 / 185 / 360 -> 149 / 115 / 220 ms, HEVC 4K HDR 177 / 181 / 294 -> 138 / 115 / 216 ms (Windows: primo fotogramma 226 / 290 ms). Prima esecuzione dopo la ricompilazione (cache fredda): 1080p 325 / 263 / 433, 4K 113 / 82 / 282. Nessuna modifica del nucleo.
- Dove andavano i millisecondi (prima): `main` a ~12 ms; `NSApplication.shared` ~65-90 ms (con libmpv che si carica in parallelo, il blocco del loader dyld lo rallenta di ~15-25 ms); da lì alla finestra ~55 ms (avvio AppKit, menu, finestra); creazione del player ~10 ms ma sul thread principale; poi dal file caricato al primo fotogramma ~170 ms: avvio VideoToolbox (~45 ms per aprire la sessione e ~50 ms per il primo fotogramma decodificato), apertura di CoreAudio (~50 ms, in serie dopo il video, bloccante) e primo disegno di mpv (~40 ms di shader e texture, non anticipabile: un disegno a vuoto subito dopo il collegamento non lo riduce).
- Cosa ha guadagnato ogni modifica: player, collegamento del renderer e apertura del file su un thread in background dalla prima riga di `main` (`Startup`), in parallelo con AppKit: ~-65 ms sul primo fotogramma; finestra creata prima di `app.run()` invece che in `applicationDidFinishLaunching`: finestra -25/-30 ms; apertura anticipata di un'unità HAL di CoreAudio su un thread (`Prewarm`): ~-45 ms; sessione hardware H.264 e HEVC di VideoToolbox creata e scartata su un thread: ~-25 ms (1080p) e ~-5 ms (4K, dopo la prima). Il `GLVideoLayer` ora si crea quando il player è pronto (`VideoView.show`), il contesto OpenGL vive in `GLRenderer`.
- Provato e scartato (nessun guadagno misurabile, ±10 ms di rumore): `hwdec=videotoolbox` o `videotoolbox-copy` al posto di `auto-safe`, `cache=no`, `vd-lavc-threads`, `initial-audio-sync=no`, `audio-buffer`, `audio-wait-open`, `video-sync`. `hwdec=no` guadagna ~35 ms sul 1080p ma costerebbe molto sul 4K HEVC. `ao=null` guadagna ~50 ms ma toglie l'audio: l'alternativa `ao` cambiata a caldo (funziona in mpv 0.42) richiederebbe una modifica del nucleo, non necessaria dopo il pre-riscaldamento di CoreAudio.
- Resta: la finestra a ~150 ms (Windows ~50): il pavimento è `NSApplication.shared` (~65 ms da solo, ~90 con libmpv in parallelo); ritardare il thread del player la porterebbe a ~120 ms ma farebbe perdere ~60 ms al primo fotogramma. "Finestra" è misurata al ritorno di `makeKeyAndOrderFront`, prima dell'avvio del run loop.
- Note per i passi seguenti: il nucleo capovolge l'immagine solo con `fbo == 0`, mentre il framebuffer del `CAOpenGLLayer` non lo è: `VideoView` mette il `GLVideoLayer` come sotto-livello con trasformazione di scala (1, -1). `render_frame` restituisce `false` senza nuovo fotogramma, quindi un ridisegno da ridimensionamento in pausa non ridisegna: il livello tiene l'ultima immagine (serve nel nucleo un modo per forzare il ridisegno, es. un parametro). `swift test` richiede `macos/ffi/generate-swift.sh --debug` (libreria debug). Il pacchetto usa la modalità linguaggio Swift 5 e `unsafeFlags` per collegare la libreria statica.
- [x] Finestra principale: barra del titolo trasparente con i semafori, proporzioni del video, dimensione iniziale, schermo intero nativo
- [x] `Theme.swift` allineato a `windows/src/theme.rs` e controlli con la grafica di Windows: barra inferiore, titolo in alto accanto ai semafori, OSD, simbolo play/pausa centrale, comparsa e scomparsa automatiche
- [x] Icona dell'app: il disegno Windows (lanterna ambra) ridisegnato a 1024 px per `Lanterna.icns`
- [x] Barra di avanzamento con capitoli, tooltip del tempo e miniatura di anteprima
- [x] Aspetto "vetro" di Windows su barra, messaggi, simbolo centrale e titolo
- [x] Video a 360°: bussola, trascinamento per guardarsi intorno, zoom e menu "Video a 360°" come su Windows
- [x] Scorciatoie da tastiera, rotella e gesti del trackpad (scorrimento orizzontale per cercare, pizzico per lo schermo intero)
- [x] Schermata vuota con la lanterna disegnata come su Windows, apertura file (⌘O), trascinamento, apertura dal Finder e con `open -a`
- [x] Barra dei menu di base con le scorciatoie
- [x] Spostamento della finestra trascinando il video; dimensioni e volume ricordati
- [ ] Verifica con input reale, catture e misure di avvio

- Binding Swift (4.A): UniFFI `=0.33.0`, tipi specchio con `From` nei due versi (non `uniffi::remote`), errore `LanternaError`. `macos/ffi/generate-swift.sh [--debug]` scrive in `macos/Generated/` (`lanterna_ffi.swift`, `lanterna_ffiFFI.h`, `module.modulemap`); il bindgen va con `--no-format` perché `swift-format` si blocca sul file generato. Si collega `liblanterna_ffi.a` con `-framework CoreFoundation -framework Security -framework SystemConfiguration`; `tools/swift-smoke.sh` ne è l'esempio funzionante (durata del campione 1080p letta da Swift). Il `RenderHost` e l'`fbo` di `render_frame` vanno chiamati sul thread del contesto GL; nelle app AppKit l'`fbo` del `CAOpenGLLayer` va letto dal framebuffer legato (non è 0).
- Controlli Mac (4.A, passo 7): `Controls/` ha barra, barra superiore, OSD, simbolo centrale e `ControlsController`, che collega `PlayerController` alle viste e decide quando mostrarle (`AutoHide.decide`, timer a colpo singolo). La barra di avanzamento ha già tracce, capitoli, ingrandimento al passaggio, clic e trascinamento (keyframe, esatto al rilascio, posizione tenuta 1200 ms). Per tooltip e miniature: `SliderView.onHover` dà la frazione sotto il puntatore (nil all'uscita), `BottomBarView.seek` è la vista, `Theme.tooltip*` e `thumbDebounce` ci sono già. Il comando `PlayerController.run`/`runKeyed` esegue i comandi su una coda, mai sul main.
- Per le scorciatoie: `ControlsController.handle(_:)` vede già i tasti (solo Spazio per ora) e chiama `activity()`; il pannello impostazioni deve impostare `AutoHide.Situation.settingsOpen` (oggi sempre false). L'OSD si usa con `ControlsController.osd(_:hold:)`.
- Differenza accettata: l'OSD sta come su Windows (pannello 56 a 24 dal bordo, pillola da 40 al centro, quindi 32 dal bordo) e non a 24 come dice la specifica; il titolo è centrato in altezza sui semafori invece che a y 18.

### 4.B Integrazioni macOS e menu

- [x] Menu completi e menu contestuale (tracce, sottotitoli, velocità, rapporto d'aspetto, sempre in primo piano), file recenti
- [x] Now Playing e tasti multimediali
- [x] Picture-in-Picture (prima una ricerca: il PiP nativo vuole `AVSampleBufferDisplayLayer`; alternativa una finestra piccola sempre in primo piano)
- [x] Pannello delle impostazioni come su Windows (⌘,), con modifiche applicate subito
- [x] Accessibilità: etichette VoiceOver e barra di avanzamento accessibile
- [x] Menu del Dock
- [x] HDR con l'API di rendering: `CAOpenGLLayer` a 16 bit in virgola mobile con EDR
- HDR (passo 19): video HDR (PQ o HLG) su schermo EDR -> layer a 16 bit in virgola mobile, spazio colore Display P3 PQ, mpv con `target-trc=pq`, `target-prim=display-p3`, `target-peak` = margine x 100 nit; stesso contesto OpenGL. Decisione al primo fotogramma (mpv conosce i colori solo allora), senza lampo SDR. Primo fotogramma a cache calda: 4K HDR ~207 -> ~240 ms, 1080p SDR invariato (~217 ms). Aggiunto `Player::set_mpv_property` nel nucleo (le opzioni dipendono dallo schermo, note solo a runtime). Non verificato: spostamento tra due schermi (uno solo disponibile).
- [x] Sottotitoli sopra la barra dei controlli mentre è visibile, che salgono e scendono con la sua animazione
- Sottotitoli sopra la barra (passo 25, passo 27): `Controls/SubtitleLift.swift` passa al nucleo `set_subtitle_bottom_inset` (funzione condivisa con Windows) con inset = barra 60 + margine 16 + spazio 8 pt (PiP: 48 + 8 + 8) moltiplicato per l'avanzamento della dissolvenza (stessa curva ease-out, 220 / 240 ms, display link solo durante l'animazione), in pixel di backing con l'altezza della vista negli stessi pixel; `nil` a 0; di nuovo a ogni ridimensionamento, schermo intero e cambio PiP, saltando i valori arrotondati uguali. Con il pannello impostazioni la barra resta e l'inset pure. Primo fotogramma h264 1080p mediana 201 ms.
- [x] Pannello «Informazioni su Lanterna» come su Windows (lanterna, versione, due pulsanti per le licenze, elenco dei componenti), nello stesso spazio delle impostazioni
- Informazioni (passo 26): `Controls/AboutModel.swift` (modello, layout e lettura di `Contents/Resources/Licenses/README.txt`), `AboutPanelView.swift` (disegno e accessibilità), `SettingsController` ospita entrambi i pannelli (aprirne uno chiude l'altro, senza nuova animazione). Voce del menu Lanterna e ultima voce del menu contestuale; `build.sh` genera `Licenses/THIRD-PARTY-NOTICES.txt` dal README.

### 4.C Distribuzione

- [x] libmpv e le sue librerie dentro `Lanterna.app`
- libmpv in `Lanterna.app` (passo 21): `macos/tools/bundle-libmpv.py` copia libmpv e le 49 librerie da cui dipende (50 dylib, 63 MB in `Contents/Frameworks`), le ricollega a `@rpath` e firma ad hoc; `build.sh release` lo esegue, il debug no. Avvio invariato (mediana primo fotogramma h264 1080p 226 -> 223 ms). Build Homebrew di mpv 0.42 e FFmpeg con `--enable-gpl --enable-version3`: l'app che la contiene va distribuita come GPL (da trattare in fase 5).
- [x] Decidere Intel o app universale: app universale
- App universale (passo 23): eseguibile e tutte le dylib in `Contents/Frameworks` contengono `arm64` e `x86_64`. `macos/tools/build-deps.sh` compila da sorgenti ufficiali con versione e SHA-256 fissati (x86_64 in cross-compilazione sul Mac arm64) mpv 0.42.0, FFmpeg 9.1, libplacebo 7.387.0, libass 0.17.5, FreeType 2.15.0, HarfBuzz 15.2.0, FriBidi 1.0.18 e dav1d 1.5.5, e unisce ogni dylib con `lipo`; anche pkgconf, meson, ninja e nasm sono compilati nella cache (`~/Library/Caches/lanterna-deps`), niente Homebrew. Prima compilazione 3 min 36 s (14 core), poi idempotente (circa 1 s). `build.sh release` la usa; la libmpv di Homebrew resta solo per i debug. 13 dylib invece di 50: bundle 66,5 MB (prima 68,4 MB solo arm64). mpv senza Lua: il core salta `osc=no` se l'opzione non esiste. Primo fotogramma h264 1080p mediana 198-217 ms (build Homebrew misurata insieme: 244-250 ms), decodifica hardware attiva; sotto Rosetta mediana 268 ms.
- [x] Associazione dei formati video
- Associazioni (passo 22): `Info.plist` dichiara un tipo di documento «Video» (ruolo Viewer, rango Alternate: Lanterna compare in «Apri con» e si può scegliere come predefinita, senza prendersi i file da sola) per i 14 formati di `VideoFiles.extensions` (stessa lista del core e del pannello Apri). Tutti hanno già un UTI di sistema; mkv, webm e ogv sono dichiarati anche come tipi importati per le versioni di macOS che non li conoscono. Verificato con `lsregister -f` e `NSWorkspace.urlsForApplications(toOpen:)`: Lanterna compare per tutte e 14. Un secondo file aperto con Finder o `open -a` sostituisce quello in riproduzione nella stessa finestra. Avvio invariato (mediana 233 ms). Windows non registra associazioni (nessun installer ancora).
- [ ] Firma Developer ID, notarizzazione e DMG (rimandata: niente account sviluppatore per ora)

## Fase 5 — Rilascio

- [ ] Verificare gli obblighi di licenza di libmpv (LGPL) e FFmpeg
- Informazioni (passo 26): i crediti nel pannello «Informazioni su Lanterna» sono fatti sul Mac (elenco dei componenti dal README delle licenze, pulsanti per la cartella `Licenses` e per `THIRD-PARTY-NOTICES.txt`); resta da verificare il resto degli obblighi.
- Fatti (passo 23): la libmpv dell'app macOS è ora LGPL-2.1 o successiva nel complesso: mpv con `-Dgpl=false`, FFmpeg senza `--enable-gpl`, `--enable-version3` e `--enable-nonfree` (lo script si ferma se configure riporta un'altra licenza), libplacebo e FriBidi LGPL-2.1+, libass ISC, HarfBuzz MIT, FreeType FTL, dav1d BSD-2. Librerie dinamiche separate (sostituibili). Testi delle licenze e README con versioni e URL dei sorgenti in `Contents/Resources/Licenses`. Mancano: sorgenti (o offerta scritta) distribuiti con i binari, crediti nella finestra Informazioni, riga di credito FTL nella documentazione; la libmpv di Windows (build shinchiro) non è stata esaminata.
- Windows (fatto): libmpv LGPL compilata dai sorgenti con `windows/tools/build-libmpv.sh` (MSYS2 UCRT64, versioni fissate e verificate con SHA-256; mpv 0.42 `-Dgpl=false`, FFmpeg 9.1 LGPL, libplacebo d3d11 + libdovi, libass DirectWrite, uchardet). DLL da 51,6 MB invece di 123, avvio più rapido (1080p 191 contro 205 ms, 4K HDR 194 contro 229) e meno memoria; installer da 17,8 MB invece di 34,7, con i testi delle licenze e `THIRD-PARTY-NOTICES.txt`. Pannello "Informazioni su Lanterna" (menu contestuale) con versione, componenti e licenze lette da `licenses/README.txt`, pulsanti per aprire licenze e note. Mancano, come sul Mac: sorgenti o offerta scritta con i binari e URL pubblico del progetto nelle note.
- [ ] Prima versione pubblica Windows
- [ ] Prima versione pubblica macOS

## Fase 6 — Interfaccia Linux (`linux/`)

- Specifica in [docs/linux-app-spec.md](../linux-app-spec.md): Rust + GTK4 + libadwaita, nucleo usato direttamente; cornice e menu da GNOME, dentro la finestra la grafica di Windows. Wayland prima, X11 funzionante.
- Si sviluppa sul Mac in una macchina virtuale UTM con Fedora Workstation aarch64 (nessun PC Linux disponibile, deciso il 2026-12-17). Le misure nella VM servono solo a confrontare versioni tra loro; il percorso video ottimizzato e X11 nativo si verificano su un PC Linux vero (anche da chiavetta USB) prima del rilascio.
- Ramo `linux-development`, creato da `macos-development` (contiene il contesto di rendering di libmpv nel nucleo) con `initial-development` unito. Ogni passo ha un ramo `linux-development-stepN-…` e una PR verso `linux-development`; gli aggiornamenti di Windows e Mac si uniscono con un merge (mai rebase).
- Tutto il codice Linux sta in `linux/` (crate `lanterna-linux` con `[workspace]` e `Cargo.lock` propri): niente modifiche a `core/` o al `Cargo.toml` della radice, salvo necessità (da segnalare nella PR).
- ID applicazione `io.github.franz_89.Lanterna`.

### 6.0 Prototipo nella macchina virtuale

- [x] Specifica e piano (passo 0)
- [x] VM pronta (passo 1): UTM con backend QEMU e schermo `virtio-gpu-gl`, Fedora Workstation aarch64, accesso SSH dal Mac con chiave, RPM Fusion con `ffmpeg` completo, `gtk4-devel`, `libadwaita-devel`, `mpv-libs`, `libepoxy-devel`, Rust; repository clonato nella VM, `bash tools/make-samples.sh` e `cargo test -p lanterna-core` passano. Sezione Linux nel README (requisiti e setup)
- VM (passo 1, PR #33): `linux/tools/vm/` crea la VM da Fedora 45 Cloud aarch64 con cloud-init (utente `lanterna` senza password, chiave ssh del Mac), poi `vm.sh provision` installa GNOME con accesso automatico, ffmpeg di RPM Fusion, dipendenze e Rust; `vm.sh run|gui` copia il repository e lancia comandi nella VM. Fedora ha mpv 0.41: il generatore di miniature del nucleo non presume più il nome `00000001.jpg` (0.41 continua a contare tra un file e l'altro). Test del nucleo nella VM: 52 + 38 passati.
- [x] Finestra vuota (passo 2): crate `linux/` con `AdwApplication` (ID sopra, `HANDLES_OPEN`, istanza singola), finestra nera con stile scuro forzato e senza lampo bianco, header bar trasparente sopra il contenuto, apertura di un file da riga di comando, `--measure` con la riga `LANTERNA_TIMING` (finestra visibile)
- Finestra vuota (passo 2): `linux/` (pacchetto `lanterna-linux`, binario `lanterna`, `[workspace]` e `Cargo.lock` propri, gtk4 0.11.5 e libadwaita 0.9.2 con GTK 4.24 e libadwaita 1.10 della VM). `AdwApplication` `io.github.franz_89.Lanterna` con `HANDLES_OPEN`: un secondo avvio con un file riusa la finestra (verificato, un solo processo). Finestra 960x540 nera da CSS, stile scuro forzato, header bar trasparente in `GtkOverlay` sopra il contenuto, titolo = nome del file. `--measure` (tolto da noi prima di GApplication) scrive `LANTERNA_TIMING` con `impl` `linux`, `loaded_ms` e `first_frame_ms` a -1, e aggiunge la riga a `timings.log` nella cartella dati del nucleo (`~/.local/share/Lanterna`, non accanto all'eseguibile come su Windows). Finestra visibile al primo `after-paint` del frame clock: 446 (a freddo), 158, 141 ms dall'avvio del processo (risoluzione dell'origine 10 ms, da `/proc`). Clippy senza avvisi.
- [x] Video con `GtkGLArea` + render API (passo 3): il player si crea su un thread in parallelo all'avvio di GTK, mpv disegna nell'area GL, callback del nucleo passate al main loop di GLib; `--measure` completo (file caricato, primo fotogramma); input lasciato all'app
- Video (passo 3): `video.rs` avvolge una `GtkGLArea` (senza profondità, senza focus né input) e lega il `render` al core: appena l'area è realizzata e il player è pronto si chiama `attach_gl_renderer`, il callback di mpv sveglia il main loop con `MainContext::invoke` (un solo `queue_render` in attesa alla volta), `render_frame` disegna nel framebuffer che GTK ha legato (`GL_FRAMEBUFFER_BINDING`), in pixel del dispositivo (scala inclusa) e con `flip_y`; il renderer si stacca all'`unrealize` con il contesto corrente. Le funzioni GL per mpv si risolvono a runtime in `gl.rs` (`glXGetProcAddressARB` solo se il contesto corrente è GLX, altrimenti `eglGetProcAddress`, poi `dlsym`). `startup.rs` crea il player su un thread dal primo istante di `main` e porta le callback del core sul main loop di GLib; il file si apre sullo stesso thread solo dopo che il renderer è agganciato (aperto prima, mpv scarta il video con «No render context set») e una seconda istanza che inoltra il file non avvia nulla. `main` imposta `LC_NUMERIC=C` prima di tutto (libmpv lo esige) e disattiva il `setlocale` di GTK. `--measure` completo con file: stampa dopo il primo fotogramma disegnato e chiude. Nella VM (virgl, GTK `GskGLRenderer`, GLES 3.0, decodifica software) h264 1080p: finestra 331-930 ms, file caricato 883-1001 ms, primo fotogramma 934-1208 ms (cinque prove); 10 s di riproduzione: 1 fotogramma saltato, 0 in ritardo, 30 fps. Sotto XWayland nella VM il video si aggancia (GL su EGL) ma il frame clock di GTK non ridisegna più dopo il primo fotogramma (succede anche con la finestra vuota del passo 2): non si arriva al primo fotogramma, da verificare su X11 reale. Con GLArea la finestra vuota costa 300-1400 ms (contro 141-158 ms del passo 2). Manca ancora: coda di stato del core con coalescenza (nessuno la usa finché non ci sono i controlli).
- Avvio (passo 4): la finestra tardava (mediana 840 ms contro i 141-158 ms del passo 2) per due motivi misurati con timestamp temporanei: realizzare la `GtkGLArea` insieme alla finestra faceva aspettare il primo disegno per circa 270-550 ms (primo fotogramma GL di GTK in virgl), e creare il player in parallelo a GTK, con libmpv caricato e `mpv_create`, ritardava di circa 150 ms l'avvio della finestra. Ora la finestra compare con il solo sfondo nero, e solo dopo il primo disegno si aggiunge l'area video e parte il thread che crea il player (il file si apre comunque quando il renderer è collegato). Cinque prove prima/dopo (mediane): finestra 840 -> 403 ms, file caricato 897 -> 870 ms, primo fotogramma 1044 -> 1052 ms. Restano 403 ms contro i 153 ms di una prova su sei: anche senza player la finestra compare a ~410 ms quasi sempre (con 153 ms a volte), quindi la variazione è dell'ambiente (compositor/virgl) e non del nostro codice. Decodifica hardware: il nucleo usa `hwdec=auto-safe` (`no` se disattivata); nella VM il sondaggio costa ~350 ms (file caricato 550 ms con `hwdec=no`, ma il primo fotogramma resta a ~1030 ms perché la decodifica software è più lenta). Restringere la lista a `vaapi,nvdec` non ha cambiato i tempi (i costi sono nei sondaggi di VAAPI/NVDEC, proprio quelli che servono sui PC veri), quindi `auto-safe` resta invariato e da verificare su un PC vero nella fase 6.C. Schermo intero: F11, F, Invio e doppio clic sul video lo attivano, Esc lo lascia, la header bar si nasconde.
- [x] Prove e misure (passo 4): 1080p H.264 di `samples/` senza scatti nella VM; ridimensionamento e schermo intero senza fotogrammi neri o vecchi (catture della finestra UTM durante l'azione); prova sotto XWayland (`GDK_BACKEND=x11`); misure di `--measure` registrate qui come riferimento della VM
- Prove visive (passo 4): tastiera e mouse simulati nella VM con `ydotool` (uinput), catture della finestra UTM con `screencapture -l` ogni ~100-250 ms. Schermo intero (F11, F) avanti e indietro e massimizza/ripristina con il video in riproduzione: nessun fotogramma nero o fermo, video sempre centrato con bande nere. XWayland non provabile nella VM (GTK smette di ridisegnare dopo il primo fotogramma anche senza video): resta per il PC vero. Ridimensionamento trascinando il bordo non provato (solo massimizza/ripristina).
- [x] Scrivere i passi della fase 6.A con quanto imparato nel prototipo (passo 5)

### 6.A Base dell'app

- Ordine come per il Mac (4.A): prima ciò che si vede sopra il video, poi input, menu e impostazioni, infine il percorso video ottimizzato. Valori e disegni da `windows/src/theme.rs` e `windows/src/ui/` (stessi nomi delle costanti), testi da `windows/src/strings.rs` (italiano per ora).
- Vetro: stessi gradienti statici di Windows (`GLASS`, `GLASS_LIGHT`, `RIM`, `TOP_SHADE`) disegnati con `GtkSnapshot`, niente sfocatura dal vivo (costa fotogrammi nella composizione di GTK).
- Wayland non permette a un'app di scegliere la posizione della finestra né di restare sempre in primo piano: la memoria della finestra salva solo dimensione e massimizzazione; la voce "Sempre in primo piano" non c'è su Linux.
- [x] Controller e finestra (passo 6): `controller.rs` con gli eventi del nucleo raccolti sul main loop (al massimo un aggiornamento di stato in attesa), `theme.rs` completo e `strings.rs`; finestra con dimensione minima 480x270, dimensione iniziale che adatta il video al 70% dell'area di lavoro al primo `on_file_loaded` (senza saltare se l'utente l'ha già ridimensionata); volume e dimensione ricordati nelle impostazioni del nucleo
  - Fatto: `controller.rs` (ponte dal nucleo al main loop con un solo aggiornamento di stato in attesa, thread dei comandi con coalescenza per chiave, impostazioni caricate all'avvio e salvate alla chiusura, anche su SIGTERM/SIGINT), `theme.rs` e `strings.rs` copiati da Windows; finestra minima 480x270, predefinita 1280x720 ridotta al 70% di uno schermo piccolo (GNOME massimizza le finestre quasi grandi come lo schermo), adattamento al video al primo `on_file_loaded` (4:3 su 1280x800: 747x560), dimensione e massimizzazione salvate (x/y a 0: Wayland non dà la posizione), volume riletto e salvato. Avvio nella VM invariato: mediane di 5 prove 426/672/854 ms (finestra/caricato/primo fotogramma) contro 429/901/1085 della base nella stessa sessione.
- [x] Controlli sopra il video (passo 7): barra inferiore in vetro (riproduci/pausa, file precedente/successivo, tempo trascorso, durata o tempo rimanente al clic, volume con muto, sottotitoli, schermo intero) con le larghezze adattive di Windows, OSD, glifo centrale animato, barra del titolo che sfuma insieme ai controlli, scomparsa automatica dopo 2 s di inattività in riproduzione (mai in pausa, sopra un controllo o con un menu aperto), cursore nascosto con i controlli
- Controlli sopra il video (passo 7): modulo `linux/src/ui/` con un solo widget `Layer` sopra il video (non riceve input; il coordinatore in `ui/mod.rs` fa il hit test dei gesti della finestra) che disegna ombra sotto l'header, barra in vetro con le larghezze adattive di Windows (640/432/308/176), OSD, glifo centrale (scala .78→1.10, 260 ms) e dissolvenze dal frame clock solo mentre qualcosa si muove. Vetro e icone (stesse forme dei glifi Segoe: triangolo arrotondato, barre, altoparlante con 1-3 onde, sottotitoli, schermo intero) sono disegnati con Cairo una volta in texture in cache: maschere di gradiente, gruppi di opacità e riempimenti di path per fotogramma facevano bloccare la GPU virtuale della VM. Barra: riproduci/pausa, precedente/successivo, tempo, barra di avanzamento (buffer, riprodotto, clic e trascinamento, capitoli), durata/rimanente al clic, muto + volume, sottotitoli (ambra + punto; `Controller::select_subtitle`), schermo intero. Scomparsa dopo 2 s in riproduzione (mai in pausa, sul controllo, in trascinamento), cursore nascosto con i controlli, Spazio/K e clic singolo sul video (dopo il tempo di doppio clic) alternano la pausa. I controlli compaiono dopo il primo fotogramma video, così non lo ritardano: `--measure` a 5 esecuzioni alternate con il passo 6, mediane finestra 388 / caricato 828 / primo fotogramma 1003 ms contro 432 / 892 / 1077; fotogrammi persi in 10 s di riproduzione: 0 con controlli visibili e 0 nascosti. Nota: nella VM ogni fotogramma lascia aperto un `sync_file` (circa 30 al secondo, anche senza i controlli): oltre i 1024 descrittori l'app si blocca dopo circa 35 s di riproduzione, da indagare a parte (nei test `ulimit -n 100000`). Non fatti: tab/frecce sui controlli, accessibilità AT-SPI, popover del menu (restano per i passi 8-10).
- Correzione fuori dai passi (trovata durante il passo 7): l'app si bloccava dopo ~35 s di video perché libmpv 0.40/0.41 crea un `glFenceSync` a ogni fotogramma con la render API e non lo cancella mai (bug mpv #17217, corretto dopo la 0.41); con virgl ogni fence è un descrittore `sync_file` e a 1024 il processo si ferma. Il nucleo ora dà a libmpv un `glFenceSync` che non crea nulla (come fanno le versioni corrette) e spegne `vd-lavc-dr`, l'unico altro uso delle fence; vale anche per la render API del Mac (lì perdeva solo un po' di memoria per fotogramma).
- [x] Barra di avanzamento (passo 8): capitoli, tooltip con tempo e anteprima (`ThumbnailGenerator` su un thread, attesa di 80 ms tra le richieste), trascinamento con ricerca ai fotogrammi chiave e posizione esatta al rilascio
- Barra di avanzamento (passo 8): tooltip sopra la barra con tempo e capitolo (stessi valori di Windows, tenuto a 8 px dai bordi) e anteprima del momento; l'anteprima la produce un thread (`ui/thumb.rs`) che crea al primo passaggio del mouse il `ThumbnailGenerator` con il suo secondo mpv, riceve solo la richiesta più recente (attesa di 80 ms dopo l'ultimo movimento), decodifica il JPEG fuori dal thread principale con `gdk::Texture::from_filename` (meno di 1 ms) e consegna i pixel al main loop; le texture restano in una cache di 48 anteprime a blocchi di 5 s. Senza video il tooltip mostra solo il tempo, come su Windows. Il trascinamento invia ricerche ai fotogrammi chiave al massimo ogni 50 ms (`ui/scrub.rs`) e al rilascio una ricerca esatta; la posizione resta sul bersaglio per 1200 ms. Capitoli con spazi e traccia che cresce da 4 a 6 px erano già nel passo 7.
- [x] Schermata vuota e apertura dei file (passo 9): lanterna ambra e pulsante "Apri file" come su Windows, `GtkFileDialog` con filtro video, trascinamento di file sulla finestra (`GtkDropTarget`), errori nell'OSD senza finestre di dialogo
  - Nota: la schermata vuota è un widget a parte sotto lo strato dei controlli e compare dopo il primo disegno della finestra (disegnarla subito costava circa 150 ms all'avvio senza file); se un file non parte (errore di mpv) si torna alla schermata vuota, se l'apertura fallisce subito (file inesistente) il video in riproduzione continua e si vede solo il messaggio; il trascinamento non ha evidenziazione, come su Windows. Non verificato nella VM: il trascinamento con il mouse.
- [x] Tastiera e mouse (passo 10): tutta la tabella delle scorciatoie di Windows con Ctrl, rotella per il volume, clic singolo dopo il tempo del doppio clic, trascinamento della finestra dall'area del video (`begin_move` del compositore), Ctrl+Q e Ctrl+W per uscire come in GNOME, Q come su Windows
  - Fatto: `input.rs` è la tabella pura dei tasti (stessi comandi di `windows/src/input.rs`; Ctrl+Q, Ctrl+W e Q chiudono) con i test di tutta la tabella, delle ripetizioni (solo salti e volume si ripetono) e dell'accumulo della rotella (un clic della rotella è un passo, il touchpad accumula 40 px per passo); `ui/commands.rs` esegue i comandi con gli stessi messaggi dell'OSD di Windows. Il controllore del tasto è in fase di cattura sulla finestra; con niente aperto Tab porta l'anello sul pulsante «Apri file». Tab nella barra muove l'anello sui controlli (solo da tastiera, tolto da un clic o da Esc), Spazio e Invio attivano il controllo. Un trascinamento dal video (oltre la soglia di GTK, non da barra, intestazione o a schermo intero) passa la finestra al compositore con `begin_move` e non mette in pausa. Il cursore del volume non toglie più il muto (come Windows); i tasti e la rotella sì. Ctrl+S salva in `Pictures/Lanterna` (cartella XDG) con l'OSD del risultato. Corretto dal passo 9: un file senza percorso locale (sftp://, trash://) mostra «Impossibile aprire il file» e le cartelle sono saltate nei file trascinati. Verificato nella VM con ydotool: Spazio, frecce, Su/Giù e rotella, M, ], Backspace, S, A, N/P, Shift+Destra in pausa, F/Invio/Esc, Ctrl+O, Ctrl+S, Tab, Q, Ctrl+Q, Ctrl+W, trascinamento della finestra. `--measure` mediane 417 / 894 / 1052 ms.
- [x] Menu (passo 11): un solo modello (come `windows/src/menu.rs`) per il menu contestuale e il menu principale della barra del titolo, con `GtkPopoverMenu`: tracce audio, sottotitoli, carica sottotitoli, velocità, proporzioni, apri file, impostazioni, informazioni
  - Fatto: `menu.rs` è il modello puro (voci, ordine, separatori, spunte, velocità 0,5 - 2, proporzioni Automatico/16:9/4:3/21:9/1:1, come `windows/src/menu.rs` senza «sempre in primo piano», Picture-in-Picture e 360, che su Wayland non ci sono o arrivano in 6.B) con sette test; `ui/menus.rs` lo trasforma in `GMenu` e azioni `GAction` con stato (tracce audio, sottotitoli con «Disattivati», velocità, proporzioni) e lo mostra in un `GtkPopoverMenu` nativo: menu contestuale (clic destro, Maiusc+F10, tasto Menu) e pulsante «open-menu-symbolic» nella barra del titolo (F10 lo apre). Stesso modello per entrambi, anche con le tracce: su un lettore sono la cosa che si cambia più spesso e il pulsante è l'unica via visibile senza clic destro. Il modello si rifà a ogni apertura (con un `GMenu` nuovo: modificare quello vecchio fa creare a GTK pagine di sottomenu doppie e il menu non si apre). I tasti mostrati nelle voci sono solo un'indicazione (attributo `accel`, nessun acceleratore registrato) perché li gestisce già il controllore dei tasti. Con un menu aperto i comandi di tastiera della finestra sono sospesi, i controlli restano visibili e Esc chiude il menu senza uscire dal pieno schermo. «Carica sottotitoli» apre un `GtkFileDialog` con i formati di mpv e mostra «Sottotitoli caricati». Impostazioni e Informazioni sono voci spente fino al passo 12. La proporzione scelta torna su Automatico a ogni nuovo file, come su Windows. Verificato nella VM con ydotool: clic destro, Maiusc+F10, sottomenu Audio, Sottotitoli, Velocità e Proporzioni con le spunte, cambio di traccia, velocità 1,5× e 4:3 con l'OSD, caricamento di `subs.ass`, menu principale, Esc a schermo intero. Non verificato: il pulsante del menu con un clic su un touchscreen.
- [x] Impostazioni e informazioni (passo 12): pannello impostazioni con lo stesso disegno e le stesse righe di Windows (lingue, modalità sottotitoli, ricorda la posizione, decodifica hardware, passi di ricerca e volume), lingua iniziale da `LANG`; sottotitoli che salgono sopra la barra (`set_subtitle_bottom_inset`); pannello "Informazioni su Lanterna" nello stesso spazio
  - Fatto: pannello disegnato a mano come su Windows (non un `AdwPreferencesWindow`): `ui/settings.rs` e `ui/about.rs` sono i modelli puri (righe, layout, tastiera, test; portati da `windows/src/ui`), `ui/panel.rs` li disegna con il `Painter` e `ui/panel_ui.rs` li collega a controlli e controllore. Il pannello vive nel `Layer` (corpo di vetro a destra, scorre di 30 px e sfuma in 260 ms, sotto la barra del titolo quando c'è) e la barra si restringe allo spazio rimasto (`layout::content_width`), come `content_width_px` di Windows; con il pannello aperto i controlli non si nascondono. Si apre con Ctrl+, e con le voci «Impostazioni…» e «Informazioni su Lanterna» del menu (ora accese), anche senza un file; Esc, il pulsante di chiusura o un clic fuori lo chiudono (il clic non fa altro), Ctrl+, sulle impostazioni le chiude e sulle informazioni le apre; una voce al posto dell'altra non rifà l'animazione. Tab, frecce, Spazio e Invio come su Windows (anello di focus solo dopo la tastiera), la rotellina scorre il pannello. Le modifiche passano da `Controller::update_settings` (applica con `Player::update_settings` e salva con lo stesso ritardo del volume). Informazioni: versione da `CARGO_PKG_VERSION` (0,1,0, come Windows e Mac); l'elenco dei componenti viene da `licenses/README.txt` e i pulsanti da `licenses/` e `THIRD-PARTY-NOTICES.txt`, cercati accanto all'eseguibile (anche `../share/lanterna`) e in `/usr/local/share/lanterna` e `/usr/share/lanterna`: oggi niente di tutto ciò è installato su Linux (libmpv è quella della distribuzione), quindi il pannello scrive «Licenze non disponibili» e non mostra i pulsanti. Sottotitoli sopra la barra: `layout::subtitle_inset_px` (barra 60 + margine 16 + spazio 8 pt per l'avanzamento della dissolvenza, in pixel fisici) arriva a `Player::set_subtitle_bottom_inset` tramite `Controller::set_subtitle_inset` solo quando il valore cambia, a ogni passo della dissolvenza, al ridimensionamento, a schermo intero e a ogni nuovo file; non parte prima del primo fotogramma. Lingue iniziali da `LANG` verificate (`LANG=en_US` su una configurazione nuova dà Inglese e Inglese). Verificato nella VM con ydotool: Ctrl+, e menu, interruttore, scelta a frecce, segmenti, passo di ricerca 10 s (la freccia salta di 10 s e il valore resta dopo il riavvio in `settings.toml`), decodifica hardware salvata, modalità «Sempre» che fa comparire i sottotitoli subito, clic su una freccia e sul pulsante di chiusura, clic fuori, informazioni, sottotitoli sopra la barra visibile e giù a barra nascosta (anche a schermo intero), pannello nello stato vuoto; 3x `--measure` senza regressioni oltre il rumore della VM. Non verificato: la decodifica hardware su una GPU vera, lo schermo a scala frazionaria, il tocco.
- [x] Percorso video ottimizzato (passo 13): libmpv disegna in un framebuffer su dmabuf passato a GTK come `GdkDmabufTexture` dentro `GtkGraphicsOffload`, attivo solo con `LANTERNA_VIDEO=offload`, ritorno automatico a `GtkGLArea` se non disponibile; nella VM si verifica solo che funzioni e ricada bene
  - Fatto: `video.rs` è ora un contenitore (`VideoFrame`) con due percorsi dietro la stessa interfaccia: `video/glarea.rs` (quello di prima, predefinito) e `video/offload.rs` + `video/dmabuf.rs` con `LANTERNA_VIDEO=offload`. Buffer GBM XRGB8888 (libgbm caricata a runtime) sul render node del display EGL di GTK, importati come EGLImage in un contesto GL nostro creato dalla superficie della finestra; mpv ci disegna senza capovolgere, la fence della GPU entra nel dmabuf (`EGL_ANDROID_native_fence_sync` + `DMA_BUF_IOCTL_IMPORT_SYNC_FILE`, altrimenti `glFinish`), al massimo 4 buffer e uno si riusa solo quando GTK ha rilasciato tutte le sue texture e la GPU ha aspettato le letture del compositor (`DMA_BUF_IOCTL_EXPORT_SYNC_FILE` + `eglWaitSyncKHR`, altrimenti `poll` di al massimo 20 ms); i buffer si liberano solo sul thread principale; si ridisegna anche al cambio di scala (verificato in pausa passando a 1,25). Ricaduta su `GtkGLArea` con una riga di log se non è Wayland o se qualcosa fallisce prima o dopo il primo fotogramma (dopo: il renderer passa a una nuova `GtkGLArea`, la traccia video si riseleziona e la riproduzione continua). Nella VM funziona: con `GDK_DEBUG=offload` a schermo intero GTK mette il video in una subsurface sotto la finestra (i controlli restano sopra); in finestra normale no («Clipped»: gli angoli arrotondati la ritagliano) e GTK compone il dmabuf senza copia. Catture giuste in finestra, schermo intero con i controlli, massimizzata e ripristinata; descrittori stabili in 2 minuti (dmabuf fissi a 6, i `sync_file` salgono a 12 e si fermano come con `GtkGLArea`); fotogrammi persi solo nei primi 10 s come con `GtkGLArea`, 0 dopo; `--measure` mediane di 5 (finestra/caricato/primo fotogramma) base 374/789/954 ms, nuovo predefinito 385/708/920, offload 384/712/916. Ricadute provate con `LANTERNA_OFFLOAD_FAIL=gbm|import|frame` e con `GDK_BACKEND=x11`. Da confermare su un PC Linux vero: che sia più veloce (CPU/GPU e consumo, scanout diretto a schermo intero), i modificatori non lineari (qui solo LINEAR), NVIDIA (sincronizzazione esplicita), lo schermo a scala frazionaria; poi diventa il predefinito.
- [x] Verifica (passo 14): prove con input simulato (`ydotool`), catture e misure di avvio, spec aggiornata
  - Fatto: giro completo come un utente nuovo (configurazione e dati spostati da parte, poi ripristinati), una cattura per fase: schermata vuota, Ctrl+O con file di h264, barra dei controlli, anteprima al passaggio sulla barra, trascinamento con ricerca al rilascio, scorciatoie (pausa, salto, volume, muto, velocità 1,25x, sottotitoli, audio) su `multi-audio-subs.mkv`, menu contestuale e menu principale (F10), impostazioni modificate e ritrovate dopo il riavvio in `settings.toml`, informazioni, schermo intero con sottotitoli sopra la barra, N/P nella cartella dei campioni, Q che chiude. Il campione HEVC 4K HDR parte con colori plausibili (resa SDR, nessun crash); il 360 si vede come immagine equirettangolare piatta (il 360 è della 6.B). Prove di robustezza: file troncato (messaggio «Impossibile aprire il file» e ritorno alla schermata vuota), file inesistente da un secondo avvio (messaggio, il lettore resta com'è), secondo avvio con un file valido (riusa la finestra). Riproduzione continua di 10 minuti (file h264 1080p generato di 700 s, percorso predefinito): descrittori 52-55 senza tendenza, memoria residente 240,5 MB al minuto 0, 244,6 MB dal minuto 1, 246,6 MB al minuto 10 (piatta). Con `LANTERNA_VIDEO=offload` a schermo intero per 3 minuti: descrittori fissi a 58, memoria 240,1 poi 244,2 MB (piatta). `cargo clippy -- -D warnings` e `cargo test` (76 prove) puliti; `cargo fmt --check` dava 392 differenze: applicato `cargo fmt` in un commit a parte. Spec e README aggiornati com'è costruita l'app.
  - Riferimento della VM a fine 6.A (mediana di 7 prove, percorso predefinito, finestra/caricato/primo fotogramma in ms dall'avvio del processo): `h264-1080p` 439/932/1076, `hevc10-hdr10-2160p` 360/835/1176, nessun file (solo finestra) 392. Come sempre in VM: servono solo a confrontare le versioni tra loro.
  - Aperto, trovato nel giro: dopo un file che non parte (per esempio `truncated.mp4` che segue `multi-audio-subs.mkv` nella cartella) N e P non fanno più nulla perché non c'è un file corrente; da valutare se la lista della cartella debba restare utilizzabile. Le informazioni scrivono «Licenze non disponibili» finché le licenze non sono installate (6.C). Dal menu principale, Su sulla prima voce non torna all'ultima (comportamento di GTK, lasciato così).


### 6.B Integrazioni Linux

- Stesso metodo della 6.A: un ramo e una PR per passo verso `linux-development`, revisione e merge prima del passo successivo. Si rifà quello che fanno Windows e Mac, con gli strumenti di GNOME.
- Il trascinamento di file sulla finestra è già fatto (passo 10): tolto da questa fase.
- Testi nuovi dell'interfaccia: in `linux/src/strings.rs`, con le stesse lingue di Windows; le traduzioni le fa Codex.
- Niente «sempre in primo piano» su Wayland: il Picture-in-Picture lo spiega all'utente (in GNOME c'è Alt+Spazio → «Sempre in primo piano»).
- [x] Passo 15: icona dell'app (le stesse immagini del Mac, in tutte le misure di GNOME), file `.desktop` con i tipi MIME dei file video (stesso elenco dell'installer di Windows) e uno script che installa l'app per l'utente in `~/.local`, così Lanterna compare tra le app e in «Apri con».
  - Nota: icona ricavata dall'icns del Mac (PNG 16-512, nessun SVG sorgente); i tipi MIME sono quelli canonici del shared-mime-info di Fedora più gli alias storici; lo script `linux/tools/install-local.sh` scrive nel `.desktop` installato il percorso completo del programma e ha l'opzione `--uninstall`. L'app non usa l'attivazione D-Bus (`DBusActivatable`) e il `.desktop` è in inglese con le voci `[it]`.
- [x] Passo 16: controlli multimediali MPRIS con le API D-Bus di GIO (play/pausa, avanti/indietro, posizione, titolo, durata e miniatura come sul Mac) e blocco del salvaschermo e della sospensione durante la riproduzione.
  - Nota: `linux/src/mpris.rs` pubblica `org.mpris.MediaPlayer2.lanterna` (play, pausa, avanti, indietro, posizione, volume, velocità, `OpenUri`; `Stop` mette in pausa come su Windows) e parte dopo il primo fotogramma, mai in `--measure`; la miniatura (al 10 % della durata, come sul Mac) è fatta da un generatore del nucleo a parte e tenuta in `~/.cache/Lanterna/mpris/`; `linux/src/inhibit.rs` blocca schermo e sospensione mentre un video è in riproduzione e solo la sospensione per i file solo audio, come fa mpv.
- [x] Passo 17: video a 360° come su Windows (scelta nel menu, trascinamento per guardarsi intorno, Ctrl+rotella per lo zoom, tasti), con le API del nucleo già presenti.
  - Nota: l'API di rendering OpenGL di libmpv usa il vecchio renderer, che rifiuta lo shader equirettangolare del nucleo (parametri `DYNAMIC`), quindi proietta l'host come sul Mac: mpv disegna l'immagine piatta in una texture fuori schermo e `linux/src/video/sphere.rs` la proietta (porta GLSL di `core/shaders/equirect.glsl`) sia nel percorso GtkGLArea sia in quello offload. Menu, tasti, trascinamento con inerzia, Ctrl+rotella, pizzico, ripristino animato e bussola come su Windows (`linux/src/ui/look.rs`, `compass.rs`, `look360.rs`).
- [x] Passo 18: Picture-in-Picture come su Windows (finestra piccola senza bordi che tiene le proporzioni, barra compatta con Ripristina), senza «sempre in primo piano» su Wayland e con un messaggio che spiega come attivarlo in GNOME.
  - Nota: PiP con il tasto `I` e la voce del menu (dopo «360°», prima di «Apri file»; Impostazioni e Informazioni disattivate in PiP), si esce con Ripristina, `I`, Esc, Invio/F11 o doppio clic; da schermo intero esce prima dallo schermo intero. Finestra larga 400 px (minimo 240) con l'aspetto del video (verticali limitati all'80 % dell'altezza dello schermo), intestazione nascosta, angoli arrotondati, barra da 48 px (Ripristina, play/pausa, Chiudi) con la stessa dissolvenza; trascinare sul video sposta la finestra (in 360° gira la vista), la bussola è nascosta. La dimensione e lo stato di massimizzazione di prima sono salvati all'ingresso e ridati uguali all'uscita; lo stato PiP non è salvato (alla chiusura si salva la finestra normale). Su Wayland né posizione né «sempre in primo piano»: al primo PiP della sessione un messaggio dice «Alt+Spazio → Sempre in primo piano» (testata nel menu finestra di GNOME, con la voce spuntata); su X11 niente tenuta in primo piano senza Xlib. Le proporzioni si impostano all'ingresso e a ogni cambio di file o di proporzioni dal menu, ma non sono imposte mentre l'utente ridimensiona (GTK 4 non ha un vincolo di proporzioni).
- [x] Passo 19: accessibilità con AT-SPI (gli oggetti accessibili di GTK per i controlli disegnati, stessi nomi, ruoli e valori di Windows), provata con Orca e Accerciser.
  - Nota: `linux/src/ui/a11y.rs` espone ogni controllo disegnato come oggetto `GtkAccessible` non widget, figlio del livello dei controlli, con nomi, ruoli e valori di `windows/src/app/uia_bridge.rs` (tabella in `describe`, coperta dai test); il focus di Tab è il focus accessibile e Orca legge ogni controllo; i cursori di posizione e volume accettano valori via AT-SPI, ma GTK non dà azioni AT-SPI agli oggetti non widget, quindi si attiva con Spazio o Invio. Niente viene creato finché uno screen reader non chiede i figli o non si usa Tab. Provato con un dump AT-SPI (Python `Atspi`) e con il log di Orca invece di Accerciser.
- [ ] Passo 20: verifica della fase 6.B nella macchina virtuale, valutazione HDR scritta nella specifica (cosa offrono GNOME e GTK, cosa serve provare su un PC con schermo HDR) e documentazione aggiornata.

### 6.C Distribuzione

- [ ] Da dettagliare: Flatpak (Flathub), build e test x86_64 su GitHub Actions, prova su un PC Linux vero (percorso ottimizzato, X11 nativo), licenze

### 6.D Allineamento con Windows

- Chiesto il 2026-12-17: finito lo sviluppo Linux (6.B e la parte della 6.C fattibile nella macchina virtuale), confrontare `initial-development` con l'app Linux e portare su Linux le funzionalità aggiunte a Windows nel frattempo.
- [ ] Da dettagliare: elenco delle funzionalità nuove di Windows (dal confronto dei rami), un passo per gruppo di funzionalità.

