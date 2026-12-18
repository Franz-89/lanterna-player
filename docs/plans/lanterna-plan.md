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

### 3.E Audio e altri formati

- Richiesta del 2026-12-17: riconoscere tutti i formati video che la libmpv inclusa già legge, aggiungere l'audio con una finestra compatta da lettore musicale, senza peggiorare i video. Poi aggiornare il sito.
- Il tipo (audio o video) si decide una volta al caricamento, dalle tracce: è audio quando non c'è una traccia video vera (una copertina `albumart` non conta). L'estensione serve solo a playlist, finestra "Apri" e installer (`.ogg` e `.mka` possono contenere video).
- Copertina disegnata dall'interfaccia (Direct2D), non da mpv: `audio-display=no` nell'istanza principale, così per l'audio mpv non avvia la grafica. La copertina la estrae il generatore delle miniature.
- Finestra audio: area client 440 × 160 DIP, larghezza regolabile (minimo 360), altezza fissa; resta dov'è e cambia solo dimensione; larghezza ricordata a parte. Copertina quadrata a sinistra (simbolo di Lanterna se manca), a destra titolo, "Artista · Album", barra di avanzamento con tempi, comandi (precedente, play/pausa, successivo, volume). Comandi sempre visibili, niente barra del titolo in alto, cursore mai nascosto.
- Schermo intero in modalità audio: copertina grande al centro con titolo e artista sotto, barra normale sempre visibile.
- Disattivati in modalità audio: PiP, vista 360°, anteprime sulla barra, rapporto d'aspetto, screenshot (voci di menu disattivate, tasti senza effetto).
- Ripresa per l'audio solo con durata di almeno 20 minuti; sotto, né ripresa né posizione salvata.
- Playlist della cartella: stesso tipo del file aperto (estensione sconosciuta: come oggi, i video).
- Interfacce del nucleo (nuovo modulo `core/src/formats.rs`):
  - `pub enum MediaKind { Video, Audio }`, `VIDEO_EXTENSIONS`, `AUDIO_EXTENSIONS`, `kind_of_path(&Path) -> Option<MediaKind>`, `is_media_file(&Path) -> bool`; `is_video_file` resta, spostato qui.
  - Video aggiunti: 3gpp, 3gp2, m1v, mpe, m2p, tod, tp, trp, evo, wtv, dvr-ms, ivf, nut, y4m, amv, bik, mj2, dav, nsv, nuv, gxf, lrv, vro (52 in tutto).
  - Audio: mp3, m4a, m4b, aac, flac, wav, w64, aif, aiff, aifc, caf, au, ogg, oga, opus, spx, wma, ape, wv, tta, tak, mpc, shn, mka, ac3, eac3, dts, thd, mlp, mp2, mpa, amr, awb, ra, dsf, dff, mp1, weba, 3ga, m4r, ec3, dtshd, bwf, gsm, voc, vqf, snd, mpga (48).
  - `Track.albumart: bool`; `MediaInfo.kind: MediaKind`, `MediaInfo.artist: Option<String>`, `MediaInfo.album: Option<String>` (dal `metadata` di mpv, chiavi senza distinzione di maiuscole; `artist`, poi `album_artist`).
  - `ResumeRules.min_duration: f64` (0 per i video, 1200 per l'audio).
  - `ThumbnailGenerator::cover_art(&self, path: &Path) -> Result<Option<PathBuf>>`: copertina incorporata; altrimenti un file accanto chiamato cover, folder, front o albumart (jpg, jpeg, png, maiuscole indifferenti); `None` se non c'è.
- Interfacce Windows: `BarMode::Audio`; `Smtc::set_metadata(kind, title, artist, album)` e `Smtc::set_thumbnail(Option<&Path>)` (tipo Music per l'audio, Video per i video).
- macOS: il nucleo vale anche lì; la finestra compatta per Mac si fa sul suo ramo.

- [x] Nucleo: modulo `formats`, estensioni, playlist dello stesso tipo, test unitari
- [x] Nucleo: `albumart`, `kind`, artista e album in `MediaInfo`, `audio-display=no`, regola di ripresa per l'audio, test
- [x] Nucleo: `cover_art` nel generatore delle miniature, test con copertina incorporata, file accanto e assente
- [x] File di prova audio in `tools/make-samples.sh`: mp3 con copertina incorporata, flac con `cover.jpg` accanto, opus senza copertina, m4b silenzioso di 25 minuti
- [x] Test d'integrazione: la libmpv inclusa ha i demuxer e i decoder di tutte le estensioni dichiarate (`demuxer-lavf-list`, `decoder-list`)
- [x] Windows: finestra compatta (dimensioni, minimo e massimo in `WM_GETMINMAXINFO`, larghezza ricordata, passaggio audio↔video nella stessa finestra)
- [x] Windows: disposizione `BarMode::Audio` con copertina, titolo, artista e album, comandi sempre visibili; schermo intero audio
- [x] Windows: PiP, 360°, anteprime, rapporto d'aspetto e screenshot disattivati in modalità audio; accessibilità dei nuovi elementi
- [x] Windows: SMTC con tipo Music, artista, album e copertina
- [x] Windows: filtri della finestra "Apri" (Tutti i file multimediali, Video, Audio, Tutti i file)
- [x] Installer: secondo ProgID `Lanterna.AudioFile` per l'audio, estensioni video nuove, `test-install.ps1`, `docs/core-spec.md` e `docs/windows-app-spec.md`
- [x] Verifica: test e clippy senza avvisi; avvio dei video invariato (1080p e 4K HDR, mediana di 7 prima e dopo); tempo d'avvio e uso di CPU/GPU di un file audio
- [x] Verifica con input reale e catture: mp3 con copertina, flac con cover.jpg, opus senza copertina, m4b ripreso, passaggio audio→video→audio, schermo intero, larghezza regolata
- [x] Sito: conteggi dei formati, testo principale "video e musica", FAQ e finestra dimostrativa
- Misure del 2026-12-17 (release, mediana di 7, prima → dopo): primo fotogramma 1080p 189 → 185 ms, 4K HDR 194 → 196 ms (invariato). Audio: mp3 con copertina 110 → 59 MB di memoria (mpv non avvia più la grafica), CPU da ~0,4% a ~0,5–1,1% di un core (tempo e barra sempre visibili; la barra si ridisegna solo quando il cursore si sposta di almeno 0,25 DIP).
- SMTC verificato con `windows/tools/Smtc.ps1`: tipo Music, titolo, artista e copertina.
- Seconda passata sui formati (2026-12-17): gli elenchi predefiniti di mpv (`video-exts`, `audio-exts`) avevano in più solo mj2 e mp1; aggiunti anche dav, nsv, nuv, gxf, lrv, vro, weba, 3ga, m4r, ec3, dtshd, bwf, gsm, voc, vqf, snd e mpga, tutti letti dalla libmpv inclusa (file di prova o lettori e decodificatori nel test d'integrazione). Esclusi: MIDI e moduli tracker (servirebbe libopenmpt), flussi grezzi (h264, hevc), file protetti (m4p, aax), playlist e cue.
- Revisione: corretto il riquadro del video rimasto della dimensione vecchia dopo audio → schermo intero → video; niente altezza compatta imposta alla finestra massimizzata; la larghezza audio non si salva quando si trascina fuori una finestra massimizzata.
- Sito: copy-lint senza errori; il gate e i controlli automatici del sito non partono su questo PC (Chrome ed Edge headless si chiudono subito); FAQ controllata a mano in Chrome a 2560 px.

### 3.F Aggiornamenti automatici e app predefinite

- Richiesta del 2026-12-17: aggiornamenti automatici attivi di default ma discreti (non come VLC, che apre una finestra sopra il video), e un'installazione che proponga Lanterna come lettore predefinito.
- Opzione "Aggiornamenti automatici" attiva di default: casella nell'installer (attività `autoupdate`, spuntata) e interruttore nel pannello impostazioni. L'installer scrive `HKCU\Software\Lanterna\AutoUpdate` (DWORD 1/0); l'app la usa finché l'utente non cambia l'interruttore (`Settings.auto_update: Option<bool>`, `None` = scelta dell'installer, se manca anche quella: attivo).
- Controllo al massimo una volta ogni 24 ore, su un thread a parte, solo dopo il primo fotogramma (o 10 s dopo l'avvio se non si apre niente): `GET https://api.github.com/repos/Franz-89/lanterna-player/releases/latest`, User-Agent `Lanterna/<versione>`, nessun altro dato. WinHTTP e BCrypt di Windows, nessuna nuova dipendenza di rete o crittografia.
- Se la versione è più recente: scarica `Lanterna-Setup-<versione>-x64.exe` in `%LOCALAPPDATA%\Lanterna\updates\` (prima `.part`), verifica lo SHA-256 con il `digest` dell'API, tiene solo l'ultimo. Errori di rete o impronta sbagliata: solo log, nessun messaggio.
- Installazione alla chiusura di Lanterna: riverifica l'impronta e avvia l'installer con `/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /SP-`; nessuna finestra.
- Al primo avvio dopo un aggiornamento: avviso "Aggiornato alla <versione>" per 4 s nella pillola OSD in alto a destra (la stessa del volume), mai al centro del video, mai finestre. Con l'opzione spenta: nessun controllo, nessuna connessione, nessuna installazione.
- App predefinite: Windows non permette a un installer di impostarsi come predefinito (dal 2024 il driver UCPD blocca le scritture in UserChoice). L'ultima pagina dell'installer ha una casella spuntata "Scegli Lanterna come lettore predefinito" che apre `ms-settings:defaultapps?registeredAppUser=Lanterna` (pagina di Lanterna su Windows 11; su Windows 10 da verificare). Non si apre negli aggiornamenti silenziosi.
- macOS: fuori da questa fase (aggiornamenti con un sistema diverso, sul suo ramo).
- Dopo la revisione: un controllo fallito (rete assente, impronta sbagliata) si ritenta dopo circa 1 ora, non 24; l'aggiornamento in attesa si annulla solo se l'installer è partito o il file non è valido; gli installer avanzati e i `.part` si cancellano al controllo successivo; il download si accetta solo da `https://github.com/Franz-89/lanterna-player/releases/download/`; le variabili di prova `LANTERNA_UPDATE_FEED` e `LANTERNA_UPDATE_VERSION` funzionano solo nelle build di debug.
- Verifica (2026-12-17): flusso completo con feed locale e installer finto (download verificato, avvio silenzioso alla chiusura, uscita in ~150 ms, avviso mostrato una volta, impronta sbagliata scartata, opzione spenta senza connessioni, offline ritenta dopo 1 h); avvio del video invariato (differenza ~3 ms, nel rumore); link delle app predefinite su Windows 10 apre la pagina generale "App predefinite".

- [x] Nucleo: `Settings.auto_update: Option<bool>` con test di lettura e scrittura
- [x] Windows: modulo `update` (confronto versioni, lettura della release, scelta dell'installer, SHA-256, stato su disco) con test unitari
- [x] Windows: controllo in sottofondo dopo il primo fotogramma, download verificato, installazione alla chiusura
- [x] Windows: interruttore nel pannello impostazioni e avviso "Aggiornato alla <versione>"
- [x] Installer: attività `autoupdate`, valore `AutoUpdate` nel registro, casella per le app predefinite nell'ultima pagina
- [x] Verifica: test e clippy; avvio dei video invariato; flusso completo con una release finta servita in locale (controllo, download, verifica, installazione alla chiusura, avviso); deep link delle app predefinite su Windows 10

### 3.G Release 0.2.0

- Contenuto: musica con finestra compatta, 100 formati (52 video, 48 audio), aggiornamenti automatici, passaggio per le app predefinite nell'installer.
- La 0.1.0 non ha l'aggiornamento automatico: chi la usa passa alla 0.2.0 a mano, dalla 0.2.0 in poi gli aggiornamenti sono automatici.
- Per le prossime release: nome dell'allegato `Lanterna-Setup-<x.y.z>-x64.exe`, release non in bozza e non pre-release, tag `v<x.y.z>`; l'app la trova entro un giorno.

- [x] Versione 0.2.0 in `windows/Cargo.toml` e `core/Cargo.toml`
- [x] Installer costruito con `installer/build.ps1` e provato con `installer/test-install.ps1` (53 controlli passati)
- [x] Release `v0.2.0` pubblicata su GitHub con l'installer; impronta SHA-256 dell'API uguale a quella locale
- [x] App 0.2.0 contro il feed vero: "nessun aggiornamento"; build di debug finta 0.1.0: scarica e verifica la 0.2.0 vera da GitHub
- [x] Sito aggiornato (aggiornamenti automatici nella scheda Windows e nelle FAQ) e verificato online

### 3.H Dimensione della finestra all'apertura di un video

- Richiesta del 2026-12-17: oggi, se la finestra è stata ridimensionata, un video nuovo non la adatta. Serve un'impostazione; il predefinito è la dimensione originale del video, senza mai uscire dallo schermo.
- Impostazione "Dimensione finestra" (`Settings.window_size`, nucleo, valori `half`, `original`, `double`, `custom`; manca = `original`). Nel pannello: selettore con Metà · Originale · Doppia · Personalizzata.
- Originale = 1 pixel del video per 1 pixel dello schermo (pixel fisici, non DIP); Metà e Doppia = 0,5× e 2×. Sempre limitata all'area di lavoro del monitor (barra delle applicazioni esclusa) tolta la cornice, mantenendo le proporzioni; mai sotto la dimensione minima della finestra.
- Si applica a ogni video aperto (anche il successivo della playlist): la finestra mantiene il suo centro e viene riportata dentro l'area di lavoro se ne uscirebbe; senza posizione salvata (primo avvio) si centra sul monitor.
- Personalizzata = comportamento attuale: la finestra resta come l'ha lasciata l'utente (dimensione e posizione salvate), i video nuovi non la cambiano.
- Finestra massimizzata, schermo intero o picture-in-picture: nessun cambiamento. La modalità audio resta com'è; tornando a un video si applica l'impostazione.
- Nessun ritardo in più prima del primo fotogramma.
- Verifica (2026-12-17): su questo schermo (area di lavoro 3840×2100, 144 DPI) Metà, Originale, Doppia e Personalizzata danno le dimensioni attese con 720p, 4K e un video piccolo, anche dopo audio → schermo intero e cambiando l'impostazione durante la riproduzione. L'adattamento avviene prima del primo fotogramma (nessun salto visibile) e costa circa 10 ms, nel rumore della misura.

- [x] Nucleo: `WindowSize` in `Settings` con lettura e scrittura e test
- [x] Windows: calcolo della dimensione (scala, limite allo schermo, minimo, centro mantenuto) con test unitari
- [x] Windows: applicazione a ogni video aperto secondo l'impostazione; Personalizzata invariata
- [x] Windows: selettore nel pannello impostazioni
- [x] Verifica: test e clippy; prova reale con 1080p, 4K e un video piccolo su questo schermo per ogni scelta, con catture

### 3.I Lingue dell'interfaccia

- Richiesta del 2026-12-17: oggi solo l'installer ha la lingua (italiano o inglese, scelta da Windows); l'app è tutta in italiano. Servono 10 lingue, scelte nell'installer e cambiabili nell'app.
- Lingue: italiano, inglese, spagnolo, francese, tedesco, portoghese (Brasile), russo, cinese semplificato, giapponese, coreano. Niente lingue da destra a sinistra (arabo, ebraico, urdu): richiederebbero di specchiare tutta l'impaginazione. Hindi rimandato.
- Testi: un file per lingua in `windows/i18n/<codice>.toml` (chiave = testo, segnaposto `{n}`); `build.rs` li trasforma in tabelle statiche, quindi nessun costo all'avvio. Se manca una chiave o un segnaposto non coincide, la build fallisce. L'italiano resta la lingua di partenza; per le lingue non previste si usa l'inglese.
- `strings.rs` diventa un modulo che restituisce il testo nella lingua attiva; le funzioni con valori dentro (velocità, volume, ripresa, capitolo, ecc.) usano i segnaposto e il separatore decimale della lingua.
- Nomi delle lingue nei selettori audio e sottotitoli (`settings_panel.rs:116`, `strings::language_name`): tradotti nella lingua dell'interfaccia. Nel selettore della lingua dell'interfaccia ogni lingua compare nel proprio nome (Deutsch, 日本語, ...).
- Scelta della lingua, in ordine: impostazione dell'app (`Settings.ui_language: Option<String>`, nucleo), poi `HKCU\Software\Lanterna\Language` scritto dall'installer, poi lingua di Windows (`util::os_language`).
- Cambio nell'app: voce "Lingua" nel pannello impostazioni, effetto immediato senza riavvio (pannelli ridisegnati, menu, pulsanti della barra delle applicazioni e nomi per l'accessibilità ricostruiti). L'app aggiorna anche i nomi dei tipi di file in Esplora risorse (`Lanterna.VideoFile`, `Lanterna.AudioFile`, `Capabilities`); il valore `Language` del registro resta quello dell'installer, così "Automatica" torna sempre alla scelta dell'installer o di Windows.
- Traduzioni fatte da Codex (regole globali), partendo dal file italiano; i termini "Lanterna" e i nomi dei formati non si traducono.
- Peso stimato: qualche decina di KB nell'eseguibile, nessuna differenza misurabile nell'avvio.
- Ordine cambiato: le traduzioni prima della scelta all'avvio, perché i test della scelta usano le lingue vere.
- Verifica (2026-12-17): test e clippy senza avvisi; catture reali delle 10 lingue (finestra vuota, riproduzione con barra, menu contestuale, impostazioni scorse fino in fondo, Informazioni): nessun glifo mancante in russo, cinese, giapponese e coreano, nessun testo italiano rimasto, separatore decimale corretto (0,75× in tedesco e russo, 0.75× in inglese). Due ritocchi: tedesco "Setzt an der letzten Position fort" (il testo lungo veniva troncato) e russo "Авто" nel selettore dei sottotitoli ("Автоматически" riempiva tutto il segmento). Avvio invariato: primo fotogramma 176 ms (1080p) e 212 ms (4K HDR), mediana di 9 dopo la prima esecuzione, contro 185 e 196 ms prima delle lingue.

- [x] Nucleo: `Settings.ui_language` con lettura, scrittura e test
- [x] Windows: file `i18n/it.toml` con tutti i testi di `strings.rs` e dei pochi testi sparsi (`settings_panel.rs`, `menu.rs`), `build.rs` con controllo di chiavi e segnaposto, `strings.rs` riscritto sopra le tabelle; app identica a oggi in italiano
- [x] Traduzioni: le altre 9 lingue con Codex; build e test che verificano chiavi e segnaposto
- [x] Windows: scelta della lingua all'avvio (impostazione, registro, Windows, inglese) con test unitari
- [x] Windows: voce "Lingua" nelle impostazioni con cambio immediato (pannelli, menu, barra delle applicazioni, accessibilità) e aggiornamento del registro e dei tipi di file (i messaggi prodotti in sottofondo si traducono quando si mostrano, non quando partono)
- [x] Verifica: test e clippy; prova reale di ogni lingua con catture (testi tagliati o sovrapposti, caratteri cinesi, giapponesi e coreani); cambio di lingua con un video aperto; avvio invariato

### 3.J Nuovo installer in Rust

- Richiesta del 2026-12-17: l'installer deve avere la stessa grafica dell'app. Scelta dell'utente: sostituire Inno Setup con un installer scritto in Rust, anche per la disinstallazione (scartati lo stile personalizzato di Inno e un'interfaccia Rust sopra Inno).
- Grafica condivisa: `theme.rs`, `gfx.rs`, `anim.rs`, `widgets.rs` e le tabelle delle lingue passano a un crate libreria comune (`windows-kit/`), usato dall'app, dall'installer e dal programma di disinstallazione. Stesso vetro scuro, accenti ambra, caratteri, animazioni, tastiera e accessibilità dell'app.
- Due eseguibili nuovi nel workspace: `lanterna-setup` (installer, con i file dell'app incorporati come risorsa compressa LZMA2, quindi firmabile normalmente) e `lanterna-uninstall` (piccolo, copiato nella cartella dell'app). Obiettivo: installer non più grande di oggi (18,7 MB) e finestra aperta in meno di 1 s.
- Schermate dell'installer: benvenuto con selettore della lingua (preselezionata quella di Windows) e opzioni (collegamento sul desktop spento, aggiornamenti automatici acceso); avanzamento; fine con "Avvia Lanterna" e "Scegli Lanterna come lettore predefinito" (entrambi spuntati, come oggi). Disinstallazione: conferma, casella "Rimuovi anche le impostazioni" (spenta), fine.
- Deve fare tutto quello che fa oggi Inno (`installer/lanterna.iss`): installazione per utente in `%LOCALAPPDATA%\Programs\Lanterna` senza permessi di amministratore; `lanterna.exe`, `libmpv-2.dll`, `licenses\`, `THIRD-PARTY-NOTICES.txt`; collegamenti nel menu Start (sempre) e sul desktop (opzione) con AppUserModelID `Lanterna.Player`; tutte le chiavi di registro in HKCU (ProgID `Lanterna.VideoFile` e `Lanterna.AudioFile`, `OpenWithProgids` dei 100 formati, `Applications\lanterna.exe` con `SupportedTypes`, `Capabilities` e `FileAssociations`, `RegisteredApplications`, `AutoUpdate`, `Language`); voce in "App installate" con versione e icona; avviso a Esplora risorse del cambio di associazioni; nessuna scrittura in `UserChoice`.
- Elenco dei formati preso da `core/src/formats.rs` invece che scritto a mano (oggi è duplicato nello `.iss`).
- Aggiornamento sopra un'installazione aperta: chiude Lanterna con il Restart Manager di Windows come fa Inno, installa in una cartella temporanea e poi sostituisce, così un errore lascia la versione vecchia funzionante. Dati dell'utente sempre conservati.
- Passaggio da Inno: se trova un'installazione Inno (chiave `Uninstall\{3F807093-0794-4001-88B8-4DE4A6C9125B}_is1`), la sostituisce e rimuove `unins000.exe`, `unins000.dat` e la vecchia voce di disinstallazione.
- Aggiornamenti silenziosi: le app 0.2.0 avviano l'installer con `/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /SP-` (`update.rs:670`), quindi il nuovo installer accetta questi parametri (e ignora gli altri parametri di Inno). In modalità silenziosa nessuna finestra, e mantiene lingua, aggiornamenti automatici e collegamento sul desktop già scelti (oggi Inno riscrive `AutoUpdate` con il valore predefinito: da verificare e non ripetere). Nome dell'allegato invariato: `Lanterna-Setup-<x.y.z>-x64.exe`. La lingua da mantenere si legge da `ui_language` nelle impostazioni dell'app (tramite `lanterna-core`), poi dal valore `Language`.
- Disinstallazione: rimuove file, collegamenti e chiavi come oggi (le chiavi `.ext` restano, si tolgono solo i valori di Lanterna); con la casella spuntata cancella anche `%APPDATA%\Lanterna` e `%LOCALAPPDATA%\Lanterna`; in modalità silenziosa conserva i dati. Il programma di disinstallazione si cancella da solo dopo aver finito.
- `installer/build.ps1` costruisce e firma (quando richiesto) app, programma di disinstallazione e installer; Inno Setup non serve più. `lanterna.iss` e `gui-lib.ps1` si tolgono quando il nuovo installer supera tutte le prove.

- Compressione (passo 2): flusso XZ/LZMA2 unico e solido (preset 9 esteso, `nice_len` 273, filtro BCJ x86), crate `lzma-rust2` in Rust puro (nessun compilatore C). Misurato su `lanterna.exe`, `libmpv-2.dll` attuale, licenze e avvisi (53,7 MB): payload 16,6 MB contro i 18.749.306 byte dell'installer Inno; `lanterna-setup.exe` 17,3 MB. Estrazione e verifica SHA-256 in circa 3 s. Zstd non adottato: XZ è già sotto Inno e non è stato misurato un guadagno di velocità che giustifichi file più grandi.
- Modalità di prova: un solo `Environment` (cartelle + prefisso del registro) scelto all'avvio. Senza opzioni usa i valori reali; con `--test-root <cartella>` (nascosta) installazione, menu Start, desktop, dati, temp, log e registro (`HKCU\Software\LanternaSetupTest\<id>`, id salvato nella cartella di prova) vanno tutti nella sandbox, e `/DIR` deve restare dentro. Test automatici e prove manuali usano solo questa modalità; in sandbox non si invia `SHChangeNotify`.
- Auto-cancellazione del disinstallatore (senza PowerShell né cmd): avviato dalla cartella di installazione, `lanterna-uninstall.exe` si copia in `%TEMP%\Lanterna-uninstall-<id>` (in sandbox sotto la radice di prova) e rilancia la copia nascosta con `--wait-handle=<n>`, un handle ereditabile (solo SYNCHRONIZE) del processo originale. La copia lo aspetta con `WaitForSingleObject` (nessun polling di PID), poi disinstalla in modo nativo e rimuove l'intera cartella, uninstaller originale compreso. La copia temporanea in esecuzione non si può cancellare da sola (come per Inno): resta in `%TEMP%` e ogni installazione o disinstallazione successiva toglie le cartelle `Lanterna-uninstall-*` rimaste. La directory corrente passa a `%TEMP%` prima di rinominare la cartella.
- Cartelle condivise (`/DIR`): l'installer scrive `install-manifest.json` con tutti i file installati. Una cartella si sostituisce o si rimuove per intero solo se ogni voce è nel manifesto precedente (o, per un'installazione Inno senza manifesto, nell'insieme noto: `lanterna.exe`, `libmpv-2.dll`, `licenses\**`, `THIRD-PARTY-NOTICES.txt`, `unins000.exe`, `unins000.dat`); altrimenti si spostano in una cartella di backup solo i file noti, si copiano i nuovi e si tolgono le cartelle rimaste vuote, senza toccare gli altri file. Un file nuovo che sovrascriverebbe un file estraneo blocca l'installazione. Rollback in caso di errore: la cartella a metà si rinomina in `.failed-<id>`, si ripristina la vecchia e poi si cancella.
- Dati dell'utente (opzione di rimozione) si cancellano per ultimi, solo dopo file, collegamenti e registro; un errore si registra senza annullare nulla. In sandbox ogni percorso letto dal registro (`InstallLocation`) deve stare nella radice di prova, i prefissi `\\?\` e `\\?\UNC\` si normalizzano prima dei confronti e i percorsi di dispositivo (`\\.\`) si rifiutano. Il log non esce mai dalla sandbox e, se non si apre, l'installazione continua senza log su file.

- [x] Crate `windows-kit/` con grafica, animazioni, controlli e lingue condivisi; app invariata (test e confronto con catture)
- [x] `lanterna-setup`: risorsa compressa con i file dell'app e verifica SHA-256, installazione in cartella temporanea e sostituzione, registro e collegamenti generati da `core/src/formats.rs`, voce in "App installate"
- [x] `lanterna-setup`: schermate (benvenuto con lingua e opzioni, avanzamento, fine) con la grafica dell'app, tastiera e accessibilità
- [x] `lanterna-setup`: aggiornamento sopra l'app aperta (Restart Manager), passaggio da un'installazione Inno, modalità silenziosa compatibile con i parametri di Inno
- Chiusura dell'app in aggiornamento: Restart Manager sui soli file exe/dll della cartella di installazione, `RmShutdown` senza forzare (attesa massima 15 s, poi errore chiaro e nessuna sostituzione). L'app chiusa da Restart Manager esce da `WM_CLOSE` (salva impostazioni e posizione di ripresa). `WM_QUERYENDSESSION`/`WM_ENDSESSION` sono ora gestiti (`App::end_session`): allo spegnimento, al riavvio o al logoff di Windows l'app salva posizione di ripresa e impostazioni in modo sincrono.
- Verifica reale (17 dicembre 2026, Windows 10 19045, sulla Lanterna 0.2.0 Inno installata): firma con un certificato di prova su `lanterna.exe`, `lanterna-uninstall.exe` e installer (17,8 MB firmato, contro 18,7 MB di Inno); passaggio da Inno con una sola voce in "App installate" e scelte mantenute; lettore predefinito invariato; aggiornamento sopra l'app aperta e silenzioso; aggiornamento avviato davvero dall'app 0.2.0 alla chiusura; schermate in italiano e in inglese; disinstallazione. Ripristino della 0.2.0 senza differenze.
- Le prove reali vanno lanciate fuori dall'app Claude: i suoi processi possono scrivere in `%APPDATA%` (menu Start compreso) attraverso la virtualizzazione MSIX, e i risultati non sono fedeli. Lo script lanciato da una PowerShell normale (due giri di passaggio da Inno, aggiornamento e disinstallazione, 50 controlli) non ha trovato cartelle `Lanterna.old-*` rimaste né collegamenti Inno ricomparsi.
- [x] `lanterna-uninstall`: schermate, rimozione completa, casella per le impostazioni, autocancellazione, modalità silenziosa
- [x] `installer/build.ps1` senza Inno, con firma di tutti gli eseguibili; dimensione dell'installer non oltre quella di oggi
- [x] `installer/test-install.ps1` riscritto per il nuovo installer: gli stessi 53 controlli più passaggio da Inno 0.2.0, aggiornamento silenzioso avviato da una vera app 0.2.0 e mantenimento delle scelte
- [x] Verifica: prova reale di installazione, aggiornamento e disinstallazione in italiano e in un'altra lingua, con catture; Windows 10 e lettore predefinito
- [x] Pulizia: tolti `lanterna.iss` e `gui-lib.ps1`, README dell'installer aggiornato

### 3.K Release 0.3.0

- [x] Versione 0.3.0, installer costruito e provato, release `v0.3.0` su GitHub; un'app 0.2.0 si aggiorna da sola alla 0.3.0
  - Requisiti dell'updater (0.2.0 e attuale, identici): release "latest" non draft e non prerelease, tag `vX.Y.Z`; un solo asset necessario, `Lanterna-Setup-0.3.0-x64.exe`, con campo `digest` `sha256:<hex>` (lo genera GitHub al caricamento dell'asset), URL sotto `https://github.com/Franz-89/lanterna-player/releases/download/`, massimo 200 MiB. Nessun file `.sha256` o firma. Costruzione: `powershell -File installer\build.ps1` (non firmato).
- [x] Sito: lingue disponibili e dimensione dell'installer aggiornate, verificato online
- Release `v0.3.0` pubblicata il 17 dicembre 2026 (installer non firmato, 17,8 MB, digest SHA-256 di GitHub verificato). La 0.2.0 Inno reale si è aggiornata da sola alla 0.3.0 alla chiusura dell'app. Sito verificato online: v0.3.0 · 17.8 MB, link all'asset v0.3.0, riga delle 10 lingue.
- Difetto trovato nell'aggiornamento automatico reale: l'installer ereditava dall'app 0.2.0 la cartella di installazione come cartella di lavoro e non riusciva a cancellare `Lanterna.old-<id>` (la cartella resta finché un'installazione o disinstallazione successiva non la toglie). Corretto dopo la 0.3.0 (#75): l'installer esce dalla cartella prima di sostituirla e l'app avvia l'installer dalla cartella degli aggiornamenti.

### 3.L Trasmissione alla TV: base comune e DLNA

- Richiesta del 2026-12-17: trasmettere il video ai televisori. Obiettivo: fare meglio di VLC in ogni aspetto (salti, sottotitoli, carico sul PC, qualità).
- Ordine deciso con l'utente: prima DLNA, provato sul suo televisore LG (webOS, che non ha Google Cast ma supporta DLNA); poi Google Cast (3.N). LG e Samsung, le marche più diffuse, supportano entrambe DLNA e nessuna delle due ha Google Cast.
- AirPlay non si fa su Windows: Apple non pubblica il protocollo per l'invio e non lo concede alle app Windows; le implementazioni esistenti sono ricostruite e si rompono con gli aggiornamenti di tvOS. Si fa sul Mac con le API di sistema (Fase 4).
- Come fa VLC 3.0 (letto nel sorgente, `modules/stream_out/chromecast`): reimpacchetta sempre tutto in un flusso MKV/WebM continuo dal proprio server; passano H.264, VP8, VP9, HEVC (non sul primo Chromecast), MP3, Opus, Vorbis, AAC fino a 2 canali; il resto lo converte con x264 solo su processore (1080p o 720p) e l'audio in MP3; nessun sottotitolo; avviso "consuma batteria" prima di convertire.
- Base comune a DLNA e Google Cast:
  - Tre casi per ogni file, decisi da una tabella di compatibilità nel nucleo (contenitore, codec video e audio, profilo, 10 bit, HDR, canali) e dalle capacità del dispositivo (per DLNA l'elenco `GetProtocolInfo` del televisore più una tabella per marca; per Google Cast i record TXT mDNS `md` e `ca`): diretto (file originale così com'è, nessun carico sul PC); reimpacchettamento (video copiato, audio convertito se il televisore non lo legge); conversione (video ricodificato su GPU, 1080p di default, 720p a scelta o con rete debole, 4K solo se il file lo è già e il televisore lo regge; HDR verso televisori SDR con tone mapping).
  - GPU solo dove serve: decodifica D3D11VA, ridimensionamento e tone mapping su GPU, codifica NVENC (NVIDIA), AMF (AMD) o QSV (Intel); ripiego sull'encoder di Windows (`h264_mf`) a 720p. L'audio si converte sul processore (costo trascurabile). Bitrate generoso (circa 8–12 Mbit/s a 1080p): in rete locale compensa la minore efficienza degli encoder GPU. x264 escluso (GPL); OpenH264 escluso (brevetti se compilato da noi).
  - FFmpeg ricompilato come librerie condivise usate da libmpv e da un piccolo `ffmpeg.exe` che prepara il flusso in un processo separato (se si blocca, il lettore non crolla). Si aggiungono solo: muxer mpegts, mp4, hls e webvtt; encoder aac, ac3, webvtt e quelli GPU; i filtri necessari. Resta tutto LGPL. Obiettivo: installer al massimo 4 MB più grande.
  - Indice dei fotogrammi chiave: con i salti in byte di DLNA non serve, perché `ffmpeg -ss` usa già l'indice del file; serve solo agli spezzoni HLS di Google Cast (3.N).
  - Server HTTP proprio, solo sull'interfaccia di rete locale, con un percorso casuale per sessione: serve solo il file in trasmissione, i suoi sottotitoli e la copertina. Richieste `Range` per i file diretti.
  - Firewall: il televisore deve scaricare dal PC e rispondere alla ricerca. L'installazione è per utente e senza permessi di amministratore, quindi la regola (HTTP e SSDP/mDNS) si aggiunge al primo uso, con una sola richiesta UAC e una spiegazione. Sulle reti "Pubbliche" un messaggio spiega come procedere.
  - Interfaccia: pulsante di trasmissione nella barra dei controlli, visibile solo se c'è un dispositivo; elenco dei dispositivi; durante la trasmissione la finestra diventa un telecomando (copertina o fotogramma, avanzamento, play/pausa, salti, volume del televisore, tracce). Alla fine della trasmissione la riproduzione riprende sul PC dallo stesso punto. Il PC non va in sospensione durante la trasmissione. Impostazione della qualità (Auto, 1080p, 720p). Testi nuovi nei file `i18n/`, tradotti da Codex.
- DLNA (UPnP AV):
  - Ricerca con SSDP (`M-SEARCH` di `urn:schemas-upnp-org:device:MediaRenderer:1`), descrizione del dispositivo, comandi SOAP ai servizi AVTransport (`SetAVTransportURI` con metadati DIDL-Lite, `Play`, `Pause`, `Seek`, `Stop`, `GetPositionInfo`), RenderingControl (volume) e ConnectionManager (`GetProtocolInfo`). Stato letto a intervalli regolari; eventi GENA solo se servono.
  - Diretto: il file originale con le intestazioni DLNA (`contentFeatures.dlna.org` con `DLNA.ORG_OP=01`); il televisore salta da solo, anche dal suo telecomando. Su un LG recente la maggior parte dei file è in questo caso (MKV, MP4, H.264, HEVC, VP9, AV1 sui modelli recenti, AC3, E-AC3; DTS dipende dall'anno).
  - Reimpacchettamento e conversione (deciso con la prova preliminare): flusso MPEG-TS continuo con lunghezza stimata e salti in byte (`DLNA.ORG_OP=01`, `Content-Length` stimata, risposte 206). Il televisore chiede una posizione in byte proporzionale al tempo; Lanterna la converte nel minuto corrispondente e fa ripartire `ffmpeg` da lì con `-copyts`, così il televisore mostra il tempo giusto. Funziona anche con i salti fatti dal telecomando del televisore.
    - Precisione: con la stima l'arrivo può sbagliare di qualche secondo. Se il salto parte da Lanterna, si usa il minuto chiesto invece della conversione dai byte. La lunghezza si stima dal bitrate di uscita (video copiato: bitrate del file; conversione: bitrate scelto più l'audio).
    - All'avvio il televisore chiede anche la fine del flusso: si risponde senza avviare la conversione.
    - Scartati: lista HLS (il LG non la dichiara; scarica gli spezzoni ma non parte) e salti a tempo con `TimeSeekRange.dlna.org` (`DLNA.ORG_OP=10`: il LG chiede il minuto, poi chiude dopo 0,2 s e resta fermo, anche con `-copyts`). Ripiego per altri televisori, se servisse: salto comandato da Lanterna con un nuovo `SetAVTransportURI` dal nuovo punto.
  - In un flusso continuo i dati partono verso il televisore appena prodotti, quindi il primo invio dopo un salto è già piccolo; il tempo che conta è quello per riaprire il file e preparare l'encoder, da tenere basso.
  - Sottotitoli: quelli dentro un file diretto li mostra il televisore; quelli esterni testuali (SRT) passati con `CaptionInfo.sec` e metadati DIDL-Lite (verificato sul LG); se sono ASS o a immagine (PGS, VobSub), convertiti in SRT quando possibile, altrimenti stampati nel video con la conversione.
- Prova preliminare del 2026-12-17 sul televisore dell'utente, LG OLED55C31LA (OLED C3 del 2023, webOS), con lo strumento di prova in Python e l'`ffmpeg` di sviluppo:
  - Al primo invio da un PC nuovo il televisore chiede sullo schermo di consentire la connessione; finché non si accetta, `Play` non risponde e lo stato resta `TRANSITIONING`. L'interfaccia deve dire di accettare sul televisore.
  - `GetProtocolInfo`: 68 voci (MP4, MKV, AVI, MPEG-TS, WMV/ASF, MPEG, molti formati audio); nessuna lista HLS.
  - Riprodotti senza conversione: MP4 H.264 1080p, MKV H.264 con DTS 5.1 (audio sentito), HEVC 10 bit HDR10 4K. SRT esterno mostrato.
  - Avvio: circa 7 s con il lettore del televisore chiuso, 2,5–4 s con il lettore già aperto. `Play` resta in attesa finché la riproduzione non parte (fino a 7,6 s): i comandi vanno mandati senza bloccare l'interfaccia.
  - Salti sui file diretti: il comando `Seek` risponde in 130–500 ms e la riproduzione riprende dopo 0,7–1,3 s, dal fotogramma chiave precedente al punto chiesto.
  - Salti con flusso continuo e salti in byte: video copiato con audio convertito circa 1,1 s; conversione con AMF o Media Foundation 1–1,7 s.
  - Primo byte da `ffmpeg` (a caldo): video copiato circa 50 ms, AMF 180–240 ms, Media Foundation 150–220 ms. Su questo PC (Radeon RX 6700 XT) `h264_mf` è veloce quanto AMF.
  - Rete: il file da 24 MB è stato scaricato dal televisore in circa 2 s (circa 100 Mbit/s in Wi-Fi).
  - VLC non trasmette in DLNA su Windows (solo Chromecast), quindi per DLNA non c'è un confronto diretto.
- Dispositivi di prova: il televisore LG dell'utente.
- Obiettivi misurati sul LG: immagine sul televisore dopo un salto (diretto e reimpacchettamento circa 1 s, conversione sotto 1,5 s), carico di processore e GPU, qualità.

- [x] Prova preliminare con l'`ffmpeg` di sviluppo e il LG: elenco dei formati accettati (`GetProtocolInfo` e prove reali), salti sui file diretti, modi per i flussi convertiti, sottotitoli esterni; tempi di avvio e di salto misurati. Decisioni annotate qui
- Build fatta il 2026-12-17 (`windows/tools/build-libmpv.sh`): FFmpeg 9.1 LGPL condiviso (`avcodec-63`, `avformat-63`, `avutil-61`, `avfilter-12`, `swscale-10`, `swresample-7`), libmpv collegata a quelle, `ffmpeg.exe` da 0,5 MB. Aggiunti muxer mpegts, mp4, hls, webvtt, srt, adts; encoder aac, ac3, webvtt, srt, h264/hevc AMF, NVENC e Media Foundation; intestazioni AMF 1.5.3 e nv-codec-headers 13.1.15.0 (MIT). `scale_d3d11` disponibile.
  - Misure: file installati 58,7 MB (+7,1 MB), installer 19,51 MB (+0,74 MB); avvio invariato (1080p 171–183 ms, 4K HDR 256–260 ms, uguale alla build vecchia nelle stesse prove). Test e clippy del workspace passano; flusso e salti sul LG rifatti con il nuovo `ffmpeg.exe` (video copiato e AMF).
  - QSV (Intel) non incluso: libvpl 2.17 non compila con mingw senza patch. Le GPU Intel restano coperte da Media Foundation.
  - AMF non accetta video a 10 bit in H.264: nella conversione serve `format=nv12` (o `scale_d3d11`) prima dell'encoder.
  - `core/src/mpv.rs` carica libmpv con `LOAD_WITH_ALTERED_SEARCH_PATH`, così le DLL di FFmpeg si trovano accanto a libmpv anche nei test.
  - Da ricordare: se cambia la versione di FFmpeg i nomi delle DLL cambiano, e l'installer deve togliere quelle vecchie. Fatto nell'unione con la 3.J (2026-12-17): `installer/build.ps1` mette nel pacchetto le sei DLL di FFmpeg e `ffmpeg.exe`, `test-install.ps1` li controlla, e il manifesto dell'installazione fa sparire i nomi vecchi a ogni aggiornamento. L'avviso di AMD nelle intestazioni AMF (nessuna licenza sui brevetti H.264/HEVC/AAC) va valutato insieme agli obblighi della Fase 5.
- [x] Build: FFmpeg come librerie condivise, libmpv collegata a quelle, `ffmpeg.exe` piccolo con muxer, encoder AAC/AC3/WebVTT/GPU e filtri; licenze e note aggiornate; app invariata (test, avvio e dimensione misurati)
- Tabella di compatibilità fatta il 2026-12-17 in `core/src/cast/` (`media.rs`, `device.rs`, `plan.rs`): `Player::cast_media()` legge il file da mpv (`file-format`, `track-list` con `codec-profile`, `video-params`; con la decodifica hardware il formato vero è `hw-pixelformat`); `DeviceProfile::for_model` applica la scheda LG webOS (anno dal nome del modello, niente DTS per il 2020–2021) sopra `GetProtocolInfo`, gli altri televisori hanno un profilo prudente (H.264 fino a 1080p, AAC/AC3/MP3); `decide()` restituisce modo, azioni su video, audio e sottotitoli e i motivi.
  - Una traccia audio diversa da quella predefinita forza il reimpacchettamento (in DLNA il televisore non sceglie le tracce). VP9, AV1 e VC-1 non entrano in MPEG-TS: se il file non va così com'è, il video si converte.
  - Dolby Vision letto da `dolby-vision-profile` della traccia: non verificato, manca un campione DV.
- [x] Nucleo: tabella di compatibilità (diretto, reimpacchettamento, conversione) per file e dispositivo, con test sui campioni
- Server e firewall fatti il 2026-12-17. Il server è nel nucleo (`core/src/cast/http.rs`, solo libreria standard), così servirà anche al Mac: porta libera sulla scheda verso il televisore (`local_ip_towards`), risponde solo agli indirizzi ammessi (403 agli altri), percorso con un token casuale, al massimo 8 connessioni; file con `Range`, sottotitolo SRT con `CaptionInfo.sec`, copertina, flusso continuo con lunghezza stimata e salti in byte (`LiveSource`), `seek_hint` per usare il minuto esatto quando il salto parte da Lanterna. Il firewall è in `windows/src/firewall.rs`: `status()` in sola lettura (regola presente, rete pubblica), `request_allow()` con una sola richiesta UAC (`netsh`, regola "Lanterna (trasmissione alla TV)" in entrata, reti private e di dominio). Strumento di prova: `cargo run -p lanterna-core --example cast_serve`.
  - Provato sul LG con il server vero: MKV con DTS e SRT così com'è (salto a 1:30 preciso) e flusso con video copiato (salto a 2:00 in circa 1,2 s, arrivo a 1:58).
  - Il LG all'avvio chiede il flusso dal 90 % circa, non dall'ultimo 1 %: la regola "ultimo 1 %" non scatta e `ffmpeg` parte per un attimo da lì. Costa poco; da rivedere nel passo della conversione.
  - Un programma nuovo che apre una porta fa comparire l'avviso del firewall di Windows; se lo si annulla, Windows crea regole di blocco. Lanterna deve quindi controllare `status()` e chiedere la regola prima di avviare il server.
  - Se il televisore non raggiunge il server, resta in `LG_TRANSITIONING` e lo `Stop` successivo impiega circa 4,6 s: mandare sempre `Stop` prima di un nuovo `SetAVTransportURI` e avvisare se la prima richiesta HTTP non arriva entro pochi secondi.
- [x] Windows: server HTTP con `Range` e intestazioni DLNA, percorso casuale e solo rete locale; regola del firewall al primo uso (funzioni pronte; la richiesta all'utente si collega nell'interfaccia)
- DLNA fatto il 2026-12-17, nel nucleo (`core/src/cast/dlna/`, solo libreria standard) invece che in `windows/`, così servirà anche al Mac: ricerca SSDP dalle schede indicate dal chiamante (non dal percorso predefinito, che sul PC dell'utente è la VPN), solo risposte MediaRenderer (il bridge Hue risponde a tutto), descrizione del dispositivo, SOAP con errori UPnP tipizzati, metadati DIDL-Lite (sottotitolo e copertina), `Renderer` con comandi bloccanti e `CastSession` con coda di comandi in un thread (stop prima di ogni caricamento, salti consecutivi uniti) e lettura di stato e posizione ogni 0,5 s. Esempio `dlna_cast` con tutta la catena.
  - Provato sul LG con `dlna_cast`: MKV con DTS e SRT così com'è (avvio 1,7 s, salto a 1:30 preciso) e flusso con video copiato (salto a 2:00: `ffmpeg` riparte esattamente da 120 s grazie a `seek_hint`, televisore di nuovo in riproduzione dopo 0,3 s). Nessun `ffmpeg` rimasto aperto.
  - Ogni nuovo eseguibile che apre una porta fa comparire l'avviso del firewall di Windows: per `lanterna.exe` va chiesta la regola prima (vedi sopra).
  - Manca il lato Windows: elenco delle schede di rete locali da passare alla ricerca (si fa con l'interfaccia).
- [x] DLNA, cioè ricerca SSDP, descrizione del dispositivo, AVTransport, RenderingControl, ConnectionManager, stato a intervalli
- Regista fatto il 2026-12-17: `CastController` (`core/src/cast/controller.rs`) collega tabella, server e sessione DLNA. `connect()` legge i formati del televisore e avvia server e sessione; `cast()` decide, serve il file con il tipo MIME giusto (anche per i file solo audio), titolo, durata e copertina nei metadati, e lo fa partire dal punto raggiunto sul PC; `stop()` restituisce l'ultima posizione per riprendere sul PC. Sottotitoli: SRT esterno (UTF-8, altrimenti Latin-1), ASS/SSA/VTT esterni convertiti in SRT con `ffmpeg.exe`, tracce di testo interne estratte in SRT (`ff-index` di mpv, al massimo 30 s; se non riesce si trasmette senza e lo si segnala). Allarme `no_connection()` se il televisore non chiede nulla entro 8 s dal caricamento.
  - `cast()` blocca durante l'estrazione dei sottotitoli: l'interfaccia lo chiama da un thread di lavoro.
  - Aggiunti i contenitori audio (MP3, FLAC, WAV, AAC; M4A/M4B come MP4, Opus e Vorbis come Ogg, WMA come ASF), con i nomi riportati davvero da mpv 0.42. Sul LG Opus non è verificato, quindi i `.opus` vanno reimpacchettati in AAC.
  - Provato sul LG con `dlna_cast --controller`: `multi-audio-subs.mkv` con la prima traccia audio così com'è (avvio 2,5 s, salto servito con `Range`), MP3 così com'è (avvio 3,3 s). Con la seconda traccia audio la tabella sceglie giustamente il reimpacchettamento (passo successivo). Sottotitoli ASS interni lasciati al televisore: resa da verificare a vista nella prova finale.
- [x] Trasmissione diretta dei file compatibili, con sottotitoli
- Reimpacchettamento e conversione fatti il 2026-12-17 (`core/src/cast/transcode.rs`): `EncoderCaps::probe` prova i codificatori in 0,4 s (AMF, NVENC, Media Foundation; QSV non compilato); `FfmpegArgs` costruisce il comando (decodifica `d3d11va`, `scale` e `format=nv12`/`p010le`, bitrate costante con tetto, GOP 2 s, AAC o AC-3, sottotitoli stampati con `subtitles=` o `overlay`); `FfmpegSource` avvia `ffmpeg` e lo chiude quando il televisore chiude. Percorso tutto su GPU (`vpp_amf`) per AMF senza sottotitoli stampati, altrimenti percorso sicuro, e ripiego automatico se il primo non parte.
  - Lunghezza stimata sempre per eccesso: reimpacchettamento (file + audio) × 1,08, conversione bitrate × durata × 1,15 (un AMF a 8 Mbit/s produceva 1,003 volte la stima con 1,08).
  - Lettura della fine da parte dell'LG (all'85–90%): la richiesta viene tenuta 400 ms e `ffmpeg` parte solo se il televisore non chiude; non consuma l'indicazione di salto.
  - HDR: senza `zscale`/`libplacebo` nel build, il tone mapping si fa con `vpp_amf` (su AMD: converte davvero ma taglia le luci alte, `Reason::HdrToneMapClipped`); con gli altri codificatori solo cambio di matrice (`Reason::HdrToneMapFlat`, colori spenti). Se servirà di meglio: aggiungere zimg al build di FFmpeg.
  - Misure su questo PC: reimpacchettamento primo byte 26–46 ms, 67× il tempo reale; 4K HEVC 10 bit → 1080p AMF primo byte 0,2–0,5 s (1,4–1,6 s da metà file), 3,6–4,2×, `ffmpeg` usa circa l'11% di un thread. `-fflags +nobuffer` peggiora, non usato.
  - Provato sul LG: MKV con la seconda traccia audio reimpacchettato (avvio 3,2 s, salto ok); MJPEG 1080p con AC-3 convertito con AMF (avvio 3,5 s, salto a 1:40 ripreso in 0,3 s). Nessun `ffmpeg` rimasto aperto.
  - Corretti nel frattempo: i video senza audio venivano reimpacchettati invece che mandati così come sono; il 403/503 del server a volte si perdeva (reset di Windows chiudendo con dati non letti).
  - Da verificare nella prova finale: NVENC (nessuna NVIDIA qui), sottotitoli PGS/DVD stampati (manca un file di prova), uscita 4K, tone mapping su un film HDR vero; h264_mf produce Baseline. Il dubbio su AMF e i metadati HDR10 è chiarito il 2026-12-18: con FFmpeg 9.1 `hevc_amf` scrive mastering display, livello di luce e i colori BT.2020/PQ su tutte e due le strade (test `kept_hdr10_carries_mastering_metadata_and_colour_tags_on_both_pipelines`).
- [x] Reimpacchettamento e conversione su GPU (NVENC, AMF, QSV, ripiego `h264_mf`) a 1080p, 720p o 4K, tone mapping HDR, sottotitoli stampati nel video; salti in byte sul flusso continuo con lunghezza stimata
- [x] Interfaccia: pulsante, elenco dei dispositivi, richiesta della regola del firewall prima di avviare il server (con avviso sulle reti pubbliche), avviso di accettare la connessione sul televisore, telecomando, ripresa sul PC alla fine, nessuna sospensione, impostazione della qualità, testi in tutte le lingue
- Interfaccia fatta (`windows/src/cast.rs`, `windows/src/app/cast_ui.rs`): ricerca 3 s dopo l'avvio e poi ogni 5 minuti, solo su schede Ethernet e Wi-Fi con indirizzo privato; pulsante nella barra visibile solo con un televisore; sottomenu "Trasmetti alla TV" nel menu contestuale (con 3.O diventa la dodicesima voce al primo livello: da sistemare lì); impostazione Auto/1080p/720p/4K; 32 testi nuovi in tutte le lingue (traduzioni di Codex).
- Il LG a volte smette di rispondere alla ricerca SSDP (anche unicast) mentre il renderer DLNA continua a funzionare: Lanterna ricorda gli ultimi 8 televisori trovati (`cast_known_tvs` nelle impostazioni) e a ogni ricerca ne legge direttamente la descrizione.
- Revisione del codice: corretti 11 casi limite (stato "in attesa" bloccato, rilanci non in ordine, richiesta del firewall dopo l'annullamento, chiusura durante uno stop, stato di pausa) e i cambi di traccia rapidi (ora un solo rilancio dopo 400 ms; un caricamento già sostituito che fallisce non chiude più la trasmissione).
- [x] Verifica: test e clippy; prova reale sul LG dall'app con MP4 H.264, MKV H.264 + DTS, AVI, WMV, 4K HDR, sottotitoli SRT; salti ripetuti, cambio di traccia; tempi e carico misurati
- Prova dall'app (17 dicembre 2026): richiesta del firewall con spiegazione e UAC (regola solo per reti private e di dominio); MP4 diretto parte in 2,5 s, pausa, ripresa, salti e volume dal PC; WMV convertito con salto a metà; MKV con due audio, cambio di traccia (anche tre di fila) rilancia con la traccia giusta; 4K HDR10 diretto parte in 3 s e la fine del video chiude la trasmissione; Interrompi riprende sul PC dal punto del televisore; chiudere Lanterna ferma il televisore, nessun ffmpeg rimasto, sospensione bloccata solo durante la trasmissione. Test `cargo test --workspace` e clippy puliti.
- [x] Verifica residua: sottotitoli ASS guardati sul televisore, PGS, perdita della rete durante la trasmissione, primo salvataggio di un televisore trovato con SSDP dentro l'app
- Il LG via DLNA non mostra i sottotitoli dentro il file (ASS in MKV) e non offre tracce da attivare, mentre mostra l'SRT separato con gli accenti: i sottotitoli di testo interni ora vengono estratti in SRT con ffmpeg (in memoria, una volta per file e traccia) e mandati separati, con il video sempre diretto; lo stile ASS si perde. Confermato sul televisore. Dal 2026-12-18, con un ASS scelto, il menu Sottotitoli durante la trasmissione offre "Mantieni lo stile dei sottotitoli (li stampa nell'immagine)": spento di serie perché obbliga a convertire il video; acceso, stampa l'ASS con i caratteri allegati al file (filtro `subtitles` di libass) e riparte dal punto raggiunto. Provato con ffmpeg e AMF su un MKV con un carattere allegato; sul televisore è in `docs/verifiche-utente.md`.
- PGS: stampati sul video durante la conversione (file di prova generato con 12 sottotitoli), visti sul televisore.
- Perdita della rete (televisore staccato): prima Lanterna non chiudeva mai la trasmissione perché il collegamento segnalava l'errore una volta sola; ora lo segnala ogni 3 interrogazioni fallite e dopo circa 15-30 s la trasmissione si chiude con l'avviso e il video in pausa sul PC al punto del televisore.
- Il LG dopo il riavvio cambia porta (da 1819 a 1212): la ricerca aggiorna l'indirizzo salvato.

### 3.M Release 0.4.0

- [x] Versione 0.4.0, installer costruito e provato, release `v0.4.0` su GitHub; aggiornamento automatico dalla 0.3.0
- [x] Sito: trasmissione alla TV descritta, dimensione dell'installer aggiornata, verificato online

- Release `v0.4.0` pubblicata come Latest: `Lanterna-Setup-0.4.0-x64.exe`, 18,8 MB (circa 1 MB in più della 0.3.0), SHA-256 `1426fe1d…5a01` uguale a quello costruito in locale; note in `docs/release-notes/v0.4.0.md`.
- `installer\test-install.ps1` nella sandbox: 92/92 controlli passati. Tutti i test del workspace passano e clippy è pulito.
- Il test `running_uninstaller_removes_everything_including_itself` falliva dopo l'unione di 4e0ef0c: il processo del test restava con la cartella corrente dentro la cartella temporanea della sandbox. Corretto solo il test, il disinstallatore era giusto.
- Aggiornamento automatico provato sulla Lanterna installata dell'utente: dalla 0.3.0 alla 0.4.0 da solo, alla chiusura.
- Sito online: schede "Cast to your TV" e "TV quality", domanda sulla TV, download 0.4.0 da 18,8 MB letto dalla release; controllato anche a 390 px di larghezza, niente esce dai bordi.

### 3.N Google Cast

- Da confermare con l'utente dopo la 3.M: per provarlo serve un dispositivo Google (Chromecast con Google TV o simile), perché il LG non ha Google Cast.
- Riusa la base comune della 3.L (tabella di compatibilità, server HTTP, conversione su GPU, interfaccia).
- Protocollo Cast (CASTV2: TLS + protobuf sulla porta 8009) con il ricevitore predefinito di Google (nessuna registrazione); TLS tramite SChannel di Windows per non aggiungere peso. Ricerca dei dispositivi con mDNS (`_googlecast._tcp`), con l'API di Windows se disponibile dalla 1809, altrimenti in Rust.
- Diretto: il file originale; il televisore salta da solo con le richieste `Range`.
- Reimpacchettamento e conversione con spezzoni HLS a richiesta (come Plex e Jellyfin): la lista completa del film si genera subito dall'indice dei fotogrammi chiave, così il televisore conosce la durata e i salti sono suoi. Lo spezzone richiesto si prepara al momento; quando arriva una richiesta lontana dalla posizione corrente, il lavoro in corso si annulla e riparte da lì. Si prepara qualche spezzone in anticipo e si cancellano quelli vecchi.
  - Con video copiato: confini sui fotogrammi chiave del file, raggruppati fino a circa 4 s. Un file con fotogrammi chiave ogni 10 s dà spezzoni da 10 s: inevitabile senza ricodificare.
  - Con conversione: spezzoni fissi da 2 s, ognuno inizia con un fotogramma chiave.
  - Invio progressivo: ogni spezzone si produce in frammenti fMP4 da circa 0,5 s, sempre della stessa durata, che partono verso il televisore mentre lo spezzone è ancora in preparazione (HTTP chunked). I frammenti non richiedono fotogrammi chiave e aggiungono poche centinaia di byte ciascuno, quindi non pesano né sulla qualità né sulle prestazioni: farli crescere dopo un salto non darebbe vantaggi.
  - Avvio anticipato: se il salto parte da Lanterna, la preparazione dello spezzone di destinazione inizia subito, in parallelo con il comando al televisore, invece di aspettare la sua richiesta.
- Sottotitoli: testuali (SRT, ASS, WebVTT, quelli dentro il file) convertiti in WebVTT e mandati come tracce (gli ASS perdono lo stile); a immagine (PGS, VobSub) stampati nel video con la conversione.
- Dispositivi di prova: da decidere con l'utente. Ricerca del 2026-12-17: l'emulatore Android TV di Android Studio e Android dentro Docker su Windows non risultano utilizzabili come ricevitori Cast (le guide di Google presuppongono un dispositivo fisico; l'emulatore e Docker Desktop stanno dietro una rete virtuale che non fa passare la ricerca mDNS). Non esiste un ricevitore Cast open source completo. Serve un dispositivo vero sulla stessa rete.

- [ ] Prova preliminare con l'`ffmpeg` di sviluppo e un dispositivo Google: lista HLS scritta a mano, spezzoni da 2, 4 e 6 s, invio progressivo a frammenti da 0,5 s; tempi di avvio e di salto misurati, anche con VLC. Decisioni annotate qui
- [ ] Nucleo: indice dei fotogrammi chiave (Cues di MKV, `stss` di MP4, nessuna decodifica) e lista HLS (video copiato e conversione), con test
- [ ] Windows: ricerca mDNS e protocollo Cast (connessione, avvio, play/pausa, salti, volume, stato, tracce, disconnessione)
- [ ] Trasmissione diretta, con sottotitoli in WebVTT
- [ ] Spezzoni a richiesta con reimpacchettamento e conversione: annullamento e ripartenza sui salti, anticipo, pulizia, invio progressivo, avvio anticipato
- [ ] Verifica: test e clippy; prova reale con i tre casi e i sottotitoli; salti ripetuti, cambio di traccia, perdita della rete; tempi e carico confrontati con VLC
- [ ] Release e sito aggiornati

### 3.O Interfaccia chiara con più funzioni: regole, menu e tasti

- Richiesta del 2026-12-17, dopo il confronto con VLC (`docs/confronto-vlc.md`): aggiungere le funzioni di VLC più usate (3.P), alcune utili a una parte degli utenti (3.Q) e i sottotitoli generati in locale (3.R). Condizione dell'utente: l'interfaccia deve restare chiara e facile da navigare anche con molte opzioni in più. Questa sezione fissa le regole e riordina il menu prima di aggiungere le funzioni; 3.P, 3.Q e 3.R le rispettano.
- Regole dell'interfaccia:
  - La barra dei comandi non cambia: nessun pulsante nuovo per queste funzioni. Sullo schermo resta solo ciò che serve a guardare.
  - Ogni funzione nuova va nel sottomenu del suo argomento (Audio, Sottotitoli, Riproduzione, Video), non al primo livello. Il primo livello del menu non supera le voci di oggi (11 tra voci e sottomenu); ogni sottomenu ha al massimo 8 voci oltre all'elenco delle tracce.
  - Una voce che non serve in quel momento è disattivata (per esempio Ruota con un file audio, Casuale con un file solo), mai nascosta in un posto diverso a seconda del caso.
  - Le regolazioni a passi (ritardi, dimensione dei sottotitoli) si fanno con i tasti e un messaggio sullo schermo ("Sottotitoli +300 ms"); nel menu compaiono il valore attuale nell'etichetta e "Azzera", non un controllo per ogni passo.
  - Ogni stato diverso dal normale (ripetizione, A-B, ritardi, dialoghi più chiari, rotazione) si vede: segno di spunta o valore nel menu, messaggio sullo schermo quando cambia, e per la ripetizione A-B il tratto evidenziato sulla barra di avanzamento. Si torna al normale con un'azione sola.
  - Le impostazioni contengono solo le scelte che valgono per tutti i file (dimensione e sfondo dei sottotitoli, file recenti, dialoghi più chiari, dispositivo audio); le regolazioni del singolo file restano nel menu. Se il pannello supera una schermata, si divide in gruppi con un titolo (Riproduzione, Audio, Sottotitoli, Finestra).
  - Ogni voce di menu che ha un tasto lo mostra accanto, come oggi; i tasti nuovi seguono VLC quando la lettera è libera.
  - Nessuna funzione nuova rallenta l'avvio o il primo fotogramma.
- Menu contestuale riordinato (11 voci al primo livello, come oggi):
  - Audio: tracce · Ritardo (valore) · Azzera ritardo · Dispositivo ▸ · Dialoghi più chiari
  - Sottotitoli: tracce · Carica sottotitoli… · Ritardo (valore) · Azzera ritardo · Dimensione ▸ · Sfondo scuro · Genera sottotitoli… (3.R)
  - Riproduzione: Velocità ▸ · Ripetizione ▸ (Spenta, File, Cartella) · Ripeti da A a B · Casuale · Playlist
  - Video: Proporzioni ▸ · Riempi lo schermo · Ruota ▸ · 360° ▸ · Istantanea
  - Sempre in primo piano · Picture-in-Picture
  - Apri file… · Apri recenti ▸ · Impostazioni · Informazioni
  - Istantanea è passata nel sottomenu Video (decisione del 2026-12-17): con Trasmetti alla TV il primo livello sarebbe arrivato a 12 voci; così sono 10 oggi e 11 con Apri recenti.
- Tasti nuovi (liberi oggi; da confermare nella prova d'uso):
  - G / H: ritardo dei sottotitoli −/+ 100 ms (come VLC)
  - Maiusc+G / Maiusc+H: ritardo dell'audio −/+ 50 ms (J e K di VLC sono già pausa e salto)
  - D: dialoghi più chiari
  - Ctrl+R: ripetizione (spenta, file, cartella)
  - B: ripetizione A-B (punto A, punto B, spenta)
  - Z: riempi lo schermo
  - Ctrl+P: pannello playlist
  - F1: riquadro con l'elenco dei tasti, diviso per argomento, chiuso con Esc o F1
- Prova d'uso a fine 3.P e 3.Q: per ogni funzione nuova, partendo dal video in riproduzione, si arriva alla voce in al massimo due livelli di menu; menu e pannelli stanno nello schermo a 1366×768 e al 200% di scala; catture prima e dopo.

- [x] Menu contestuale riordinato come sopra (Riproduzione e Video come sottomenu, Velocità, Proporzioni e 360° spostati dentro), con test di `menu::build`; testi in tutte le lingue
- [x] Riquadro dei tasti (F1) generato dalla stessa tabella di `input.rs`, con tastiera e accessibilità; testi in tutte le lingue
- [x] Verifica: test e clippy; catture del menu e del pannello prima e dopo, a 1366×768 e al 200%
- [x] Finestre di conferma (firewall e rete pubblica nella trasmissione) scure come l'app al posto del riquadro di sistema chiaro

- Menu: primo livello Traccia audio, Sottotitoli, Riproduzione ▸ (Velocità), Video ▸ (Proporzioni, 360°, Salva schermata), Sempre in primo piano, Picture-in-Picture, Trasmetti alla TV, Apri file, Impostazioni, Informazioni: 10 voci. Controllato a schermo con i sottomenu aperti.
- F1: tabella unica `BINDINGS` in `input.rs` (48 righe) da cui nascono sia i tasti sia il riquadro; `map_key` si comporta come prima (test invariati). Riquadro con descrizione a sinistra e tasti a destra, misurati con DirectWrite; colonne bilanciate, scorrimento con rotella e tasti quando non entra. Controllato in italiano e tedesco a 1920×1080, 1366×768 e 700×420 (al 150% equivale a circa 470×280 DIP, più piccolo di 1366×768 al 200%).
- Il pannello impostazioni non cambia nella 3.O: le voci nuove arrivano con la 3.P, che controlla se serve dividerlo in gruppi.
- Finestra di conferma: finestra propria con il tema dell'app (cornice scura, pulsante principale ambrato), tastiera (Tab, frecce, Invio, Esc), pulsanti veri per l'Assistente vocale, DPI per monitor; prova con `lanterna.exe --debug-ask [--debug-lang xx]` solo nelle build di debug.

### 3.P Funzioni di uso comune

- Le lacune rispetto a VLC che riguardano la maggior parte degli utenti. libmpv le sa già fare quasi tutte: si aggiungono comandi e voci, non librerie, quindi l'installer non cresce.
- Ritardo dei sottotitoli: proprietà `sub-delay`, passi da 100 ms. Ritardo dell'audio: `audio-delay`, passi da 50 ms (cuffie e casse Bluetooth).
- Ritardi e tracce ricordati per file: `ResumeEntry` (oggi posizione, durata, data) guadagna ritardo dei sottotitoli, ritardo dell'audio e tracce scelte, facoltativi (`#[serde(default)]`, così i file vecchi si leggono ancora). Si salvano anche quando la posizione non è da riprendere; le tracce ricordate hanno la precedenza sulla scelta automatica per lingua.
- File recenti: la tabella di ripresa conserva solo un hash, quindi serve un elenco a parte nel nucleo (`recent.json`, ultimi 20 percorsi con posizione e durata; i file spariti si tolgono quando si mostrano). Schermata vuota: "Continua a guardare" con fino a 5 file, miniatura (modulo `thumbnails`) e avanzamento; menu: "Apri recenti ▸" con fino a 10 file e "Cancella elenco". Impostazione "Ricorda i file recenti" (accesa), che spenta svuota l'elenco.
- Dimensione dei sottotitoli: Piccola, Normale, Grande, Molto grande (`sub-scale` 0,75 · 1 · 1,25 · 1,5), nel menu e come predefinito nelle impostazioni. Sfondo scuro: `sub-border-style=background-box` per i sottotitoli di testo (SRT, WebVTT); gli ASS tengono il loro stile e cambiano solo dimensione. Lo spostamento sopra la barra (`sub-pos`) deve continuare a funzionare con ogni dimensione.
- Ripetizione: Spenta, File (`loop-file`), Cartella. La playlist della cartella è del nucleo (`playlist.rs`, oggi senza giro), quindi "Cartella" si fa lì: dopo l'ultimo file torna al primo.
- Dispositivo di uscita: elenco da `audio-device-list`, prima voce "Predefinito di Windows" (`auto`, segue i cambi di Windows). La scelta si ricorda per nome; se il dispositivo non c'è più si usa il predefinito con un messaggio.
- Dialoghi più chiari: un filtro audio di FFmpeg (`af`) che comprime la dinamica e, quando l'uscita è stereo e la traccia multicanale, alza il canale centrale nel downmix. Filtro esatto da scegliere con prove d'ascolto sui campioni e un film vero; scelta ricordata nelle impostazioni. Carico sul processore misurato.
- Più file insieme: oggi il trascinamento apre solo il primo file (`wndproc.rs`, `DragQueryFileW` con indice 0) e la seconda istanza passa un file solo. Più file trascinati o selezionati in Esplora risorse diventano la playlist, nell'ordine ricevuto, al posto di quella della cartella.

- [x] Nucleo: ritardi e tracce in `ResumeEntry` con compatibilità dei file vecchi; elenco dei recenti; ripetizione della cartella in `playlist.rs`; playlist da un elenco di file; impostazioni nuove (dimensione e sfondo dei sottotitoli, recenti, dialoghi più chiari, dispositivo audio); tutto con test
- [x] Windows: ritardo dei sottotitoli e dell'audio (tasti, menu, messaggi), salvati e ripresi per file
- [x] Windows: dimensione e sfondo dei sottotitoli nel menu e nelle impostazioni, anche con la barra visibile
- [x] Windows: ripetizione (file e cartella) e dispositivo di uscita audio
- [x] Windows: dialoghi più chiari, con un filtro provvisorio; la prova d'ascolto è in `docs/verifiche-utente.md`
- [x] Windows: file recenti nella schermata vuota e nel menu, con l'impostazione per spegnerli
- [x] Windows: più file trascinati o passati da Esplora risorse diventano la playlist
- [x] Pannello impostazioni diviso in gruppi con titolo (Riproduzione, Audio, Sottotitoli, Finestra) se le voci nuove lo fanno uscire da una schermata
- [x] Testi nuovi in tutte le lingue
- [x] Verifica: test e clippy; prova reale di ogni funzione con catture; ritardi e tracce ripresi dopo la chiusura; prova d'uso della 3.O; avvio invariato (cuffie Bluetooth e uscita HDMI in `docs/verifiche-utente.md`)
- [x] Release e sito aggiornati (0.5.0, 2026-12-18)

- Menu (11 voci al primo livello): Traccia audio ▸ (tracce, Ritardo: valore, Azzera ritardo, Dispositivo di uscita ▸, Dialoghi più chiari), Sottotitoli ▸ (tracce, Carica, Ritardo: valore, Azzera, Dimensione ▸, Sfondo scuro), Riproduzione ▸ (Velocità ▸, Ripetizione ▸), Video ▸, Apri recenti ▸ (fino a 10 file e Cancella elenco).
- Tasti: G/H ritardo dei sottotitoli ±100 ms, Maiusc+G/Maiusc+H ritardo dell'audio ±50 ms, D dialoghi più chiari, Ctrl+R ripetizione; messaggio sullo schermo a ogni cambio; elencati nel riquadro F1.
- Filtri dei dialoghi più chiari (provvisori): compressore e limitatore; con traccia multicanale e uscita stereo anche un downmix che alza il canale centrale (`pan=stereo|FL=FC+0.30*FL+0.30*BL+0.30*SL|…`).
- Dispositivo di uscita letto dall'mpv del lettore quando si apre il menu; se il dispositivo ricordato manca si usa quello di Windows con un avviso, senza dimenticare la scelta.
- Schermata vuota: titolo, Apri file, poi "Continua a guardare" con fino a 5 file non finiti (miniatura e avanzamento), quante righe stanno nella finestra. I recenti si salvano ogni 30 s durante la riproduzione.
- Più file da Esplora risorse: Windows avvia un processo per file; le richieste che arrivano entro 1,5 s l'una dall'altra si uniscono in una sola playlist in ordine di nome (provato con 4 processi avviati insieme). `MultiSelectModel=Player` scartato: con un comando semplice Windows non passa tutti i file.
- Avvio misurato con `--measure` (release, mediana di 7 prove): 1080p 199-203 ms contro 189-211 prima, HEVC 2160p 234-236 contro 226-227: nel rumore.


### 3.Q Video, ripetizione A-B e playlist

- Funzioni utili a una parte degli utenti, scelte dall'utente il 2026-12-17. Escluse per ora: apri indirizzo, vai a un tempo, sottotitoli da OpenSubtitles, YouTube.
- Riempi lo schermo: `panscan=1` taglia le bande nere fino a riempire la finestra (schermi 21:9, film letterbox); si combina con le proporzioni scelte; non si applica ai video a 360°.
- Ripetizione A-B: `ab-loop-a` e `ab-loop-b`. B la prima volta fissa A, la seconda B, la terza la toglie; il tratto si vede sulla barra di avanzamento; si toglie da sola cambiando file.
- Ruota: 0°, 90°, 180°, 270° (`video-rotate`), sommata alla rotazione dei metadati. La finestra si adatta alle nuove dimensioni secondo la 3.H; la rotazione si ricorda per file come i ritardi.
- Deinterlacciamento automatico, senza interfaccia: per le registrazioni TV (`.ts`, DVD copiati). Verificare se mpv 0.42 accetta `deinterlace=auto`; altrimenti attivarlo solo per le tracce che il file dichiara interlacciate. Nessun costo sui video progressivi.
- Casuale: ordine casuale della playlist senza ripetizioni, il file in corso resta il primo; spento si torna all'ordine naturale dal file in corso. Si combina con la ripetizione della cartella (nuovo ordine a ogni giro).
- Pannello playlist: pannello laterale con il vetro dell'app, elenco dei file della playlist (cartella o file aperti insieme) con il file in corso evidenziato; clic o Invio per saltare a un file; Ctrl+P o menu per aprirlo, Esc o clic sul video per chiuderlo; tastiera e accessibilità come gli altri pannelli. Niente riordino né salvataggio delle playlist.

- [x] Nucleo: rotazione nella voce di ripresa; ordine casuale in `playlist.rs`; con test (fatto con il nucleo della 3.P)
- [x] Windows: riempi lo schermo e rotazione (con adattamento della finestra)
- [x] Windows: ripetizione A-B con il tratto sulla barra di avanzamento
- [x] Windows: deinterlacciamento automatico, verificato su un campione interlacciato e su uno progressivo
- [x] Windows: casuale e pannello playlist
- [x] Testi nuovi in tutte le lingue
- [x] Verifica: test e clippy; prova reale di ogni funzione con catture; prova d'uso della 3.O; avvio invariato
- [x] Release e sito aggiornati (0.6.0, 2026-12-18)

- Menu Video: Riempi lo schermo (Z; `panscan`, spento con i video a 360°), Ruota ▸ 0°/90°/180°/270° (si somma alla rotazione del file, ricordata per file; la finestra si adatta come all'apertura di un file, anche in Picture-in-Picture e al ripristino da massimizzata).
- Menu Riproduzione: Ripeti A-B (B: primo punto, secondo punto, annulla; tratto arancione sulla barra, annullato al cambio di file), Casuale (spento con un solo file), Playlist (Ctrl+P: pannello laterale con il file corrente evidenziato, clic o Invio per saltare, Esc per chiudere; Spazio e Invio attivano la riga solo con l'anello di focus visibile).
- Deinterlacciamento: `deinterlace=auto` di mpv 0.42 all'avvio; attivo sul campione MPEG-2 interlacciato, spento sui progressivi (test d'integrazione).
- Campioni nuovi in `tools/make-samples.sh`: `mpeg2-interlaced.ts` e `rotated-90.mp4` (rotazione nei metadati).
- Avvio (`--measure`, release, mediana di 7 prove): 1080p 156 ms contro 157 della 0.5.0; HEVC 2160p 208-247 contro 209-213, nel rumore.
- Codex ha finito la quota a metà lavoro (2026-12-18): il resto l'ha completato un agente Claude.

### 3.R Sottotitoli generati e tradotti in locale

- Richiesta del 2026-12-17: generare i sottotitoli dall'audio e tradurli, sul PC, senza servizi online. VLC li ha mostrati a gennaio 2025 ma non li ha ancora rilasciati (stabile 3.0.24): sarebbe la funzione con il vantaggio più netto.
- Riconoscimento del parlato con whisper.cpp (licenza MIT) sulla GPU (Vulkan, che funziona con AMD, NVIDIA e Intel), con ripiego sul processore. Audio estratto con libmpv o con l'`ffmpeg.exe` già incluso.
- Peso: nulla nell'installer. Motore e modello si scaricano alla prima richiesta, con dimensione mostrata prima di scaricare e verifica SHA-256, in `%LOCALAPPDATA%\Lanterna\models`; nelle impostazioni si vede lo spazio usato e si può cancellare.
- Uso: Sottotitoli ▸ Genera sottotitoli… La generazione parte dalla posizione corrente e resta avanti rispetto alla riproduzione, così si guarda subito; i sottotitoli compaiono come una traccia in più e si salvano in cache per riaprire il file senza rifarli. Lingua del parlato riconosciuta da sola, modificabile.
- Traduzione: whisper traduce solo verso l'inglese, per le altre lingue serve un modello di traduzione. Attenzione alle licenze: NLLB è solo per uso non commerciale e va escluso; da confrontare MADLAD-400 (Apache 2.0), i modelli Opus-MT (CC-BY 4.0, uno per coppia di lingue) e un piccolo modello linguistico con licenza aperta.
- Traduzione con modelli esterni, in aggiunta a quella locale (che resta la predefinita): da considerare.
  - Via API, con la chiave dell'utente: Gemini, Claude, OpenAI, usando solo i modelli veloci ed economici (fascia Flash, Haiku, mini). Esce dal PC solo il testo dei sottotitoli, non l'audio, e solo dopo un avviso esplicito. Chiave conservata in Gestione credenziali di Windows, non nel file delle impostazioni.
  - Con modelli installati tramite app sul PC: le app desktop di ChatGPT e Claude non offrono un'interfaccia per altri programmi; Ollama e LM Studio sì (server locale compatibile con l'API di OpenAI), quindi un solo collegamento coprirebbe entrambi i casi.
- Prima di costruire, una prova che decide modello, velocità e fattibilità; senza un risultato buono la sezione si ferma lì.

- [x] Prova preliminare: whisper.cpp con Vulkan sulla RX 6700 XT e sul solo processore, modelli di più dimensioni, su parlato italiano e inglese (letture LibriVox di Pinocchio, circa 10 minuti ciascuna: audio pulito, nei film la qualità sarà più bassa); velocità rispetto al tempo reale, qualità e memoria misurate; modelli di traduzione confrontati per qualità, peso e licenza. Decisioni annotate qui

- Esito del riconoscimento (2026-12-18), velocità in volte il tempo reale, errore sulle parole in italiano:
  - GPU (Vulkan): large-v3-turbo q5_0 12-16× e 6,9% (574 MB, circa 1 GB di VRAM); small q5_1 17× e 13%; medium q5_0 10× e 8%.
  - Solo processore (Ryzen 5 3600, 6 thread): small q5_1 3× e 12-13% (190 MB); base 8-11× ma 19-23%; turbo 1× (troppo lento).
  - Lingua riconosciuta bene da tutti i modelli con `-l auto` (il predefinito di whisper-cli è `-l en`, da non usare). `--translate` verso l'inglese: buono con medium, il turbo non traduce.
  - Il turbo in inglese a tratti scrive in maiuscolo e salta l'inizio: da provare `-mc 0` e il VAD.
- Decisioni sul riconoscimento:
  - whisper.cpp come processo esterno (`whisper-cli`), scaricato alla prima richiesta con verifica SHA-256; nessun peso nell'installer e nessun conflitto con il ggml di altri componenti.
  - whisper.cpp non pubblica binari Windows con Vulkan: si compila nella CI del progetto (CMake e Vulkan SDK sul runner Windows) e si pubblica come allegato di una release di servizio (prerelease, mai "Latest", così l'aggiornamento automatico e il sito non la vedono). Ripiego: la build CPU ufficiale.
  - Modello: large-v3-turbo q5_0 con la GPU, small q5_1 senza; una micro-prova di 30 s sceglie il più piccolo se il primo resta sotto 2× il tempo reale.
- Esito della traduzione (30 righe di libro e 30 di dialoghi da film per direzione):
  - Qwen2.5-1.5B, Qwen3-1.7B e Qwen3-4B (Apache 2.0): scarsi da inglese a italiano (2 righe su 3 con errori per il 4B).
  - Gemma 3 4B QAT q4_0 (termini d'uso Gemma, 2,5 GB, circa 3,4 GB di VRAM, 5-12 s per 30 righe sulla GPU): il migliore, modi di dire resi bene, ma circa 1 riga su 4-6 con un errore e qualche parola inventata; buono anche verso tedesco e giapponese.
  - Opus-MT con CTranslate2 (86 MB per coppia, solo processore, 2-5 s per 30 righe): discreto ma letterale sui modi di dire, a volte salta mezze frasi; una coppia di lingue per modello, quasi sempre da o verso l'inglese.
  - MADLAD-400: il GGUF ufficiale non si carica nel llama.cpp attuale. NLLB escluso (non commerciale).
- Decisioni sulla traduzione:
  - Locale: Gemma 3 4B via `llama-server` (Vulkan), scaricato solo su richiesta con i termini d'uso mostrati prima del download, a gruppi di 10 righe con 2 righe di contesto. Presentata come traduzione automatica approssimativa. Senza GPU adatta la traduzione locale non si offre (sul processore un 4B impiega minuti per 30 righe).
  - Esterna, facoltativa: un solo client compatibile con l'API di OpenAI copre Gemini, Claude e OpenAI (modelli veloci: fascia Flash, Haiku, mini) con la chiave dell'utente in Gestione credenziali, e Ollama o LM Studio in locale. Esce dal PC solo il testo dei sottotitoli, dopo un avviso esplicito.
- Architettura (decisa il 2026-12-18):
  - Processi esterni, figli di Lanterna in un Job object (si chiudono con lei): `whisper-server.exe` tiene il modello caricato e riceve un pezzo alla volta via HTTP su 127.0.0.1; `ffmpeg.exe` (già incluso) estrae pezzi di 30 s a 16 kHz mono dalla traccia audio in uso; `llama-server.exe` per la traduzione locale.
  - File scaricati in `%LOCALAPPDATA%\Lanterna\models`, archivi zip estratti con il `tar.exe` di Windows (presente da Windows 10 1809). Sottotitoli generati in `%LOCALAPPDATA%\Lanterna\subtitles`, uno per file, lingua e traccia audio, con l'elenco dei tratti già fatti.
  - Catalogo fisso nel codice: per ogni componente URL, dimensione e SHA-256. Motore whisper dalla release di servizio del progetto; modelli da Hugging Face `ggerganov/whisper.cpp` e `ggml-org/gemma-3-4b-it-qat-GGUF` a una revisione fissata; `llama-server` dalla release Vulkan ufficiale di llama.cpp.
  - Nessun download senza conferma: la finestra di conferma dice cosa, quanto pesa e dove va.
- [x] Motore: build Vulkan di whisper.cpp nella CI (tag `whisper-runtime-*`, release di servizio non "Latest"), provata qui sulla GPU e sul solo processore
  - `whisper-runtime-2` (whisper.cpp v1.9.6, Vulkan SDK 1.4.370.0, runtime MSVC statico, backend caricati a richiesta): 19,5 MB. Sulla RX 6700 XT turbo q5_0 11,6× il tempo reale (caricamento compreso); solo processore (`-ng`) small q5_1 2,4×; senza il backend Vulkan ripiega sul processore. `whisper-runtime-1` (aveva bisogno del runtime Visual C++) è stata eliminata il 2026-12-18 insieme al suo tag.
  - whisper-server: `POST /inference` multipart (`file`, `response_format=verbose_json`, `language`, `temperature`); la lingua predefinita è `en`, quindi si manda sempre `auto` o il codice. `POST /load` con `model=<percorso>` cambia modello senza riavviare.
- [x] Nucleo: catalogo dei componenti, cache dei sottotitoli generati con i tratti già fatti, scelta del prossimo pezzo avanti rispetto alla riproduzione, client di whisper-server e del server di traduzione (API compatibile con OpenAI), con test
- [x] Windows: generazione avanti rispetto alla riproduzione, traccia in più, avanzamento visibile, annullamento
- [x] Traduzione nella lingua dei sottotitoli preferita
- [x] Impostazioni: modello scelto, spazio usato, cancellazione; testi in tutte le lingue
- [x] Verifica: test e clippy; prova reale su letture in italiano e inglese (i film veri, con musica e rumore, sono in `docs/verifiche-utente.md`); avvio invariato; nessun download senza conferma

- Menu Sottotitoli: Genera sottotitoli… (poi "Interrompi (NN%)" o "Annulla download (NN%)"), Lingua parlata ▸ (Automatica e le lingue), Traduci in <lingua> (lingua preferita dei sottotitoli, altrimenti quella dell'interfaccia; spenta se la lingua è già quella o se i sottotitoli sono immagini).
- Download: conferma con cosa, quanto e dove; motore 20 MB più modello accurato 574 MB con una scheda video dedicata (trovata con Vulkan), veloce 190 MB altrimenti; per la traduzione locale llama-server 31 MB più Gemma 2,5 GB, con il link ai termini d'uso Gemma. `.part` per ogni download, verifica di dimensione e SHA-256, zip estratti con `tar.exe`.
- Tempi su questo PC: dal clic alla prima riga 6,2 s col modello accurato (poi 22× il tempo reale), 5,3 s con quello veloce; traduzione locale pronta in 5,2 s, prime righe tradotte in 3,4 s. A fine finestra di anticipo la generazione completa il resto del file in sottofondo.
- Traduzione online: OpenAI, Google Gemini, Anthropic Claude, Ollama e LM Studio sul PC, o un altro servizio compatibile con OpenAI. Chiave in Gestione credenziali di Windows per servizio e indirizzo, mai in `settings.toml` né nei log; avviso prima del primo invio (solo il testo dei sottotitoli); `http://` verso un altro computer rifiutato se c'è una chiave; nessun redirect seguito.
- ffmpeg.exe ricompilato con l'encoder PCM e il muxer WAV per i pezzi di audio (+11 KB, avvio invariato: 1080p 160 ms, HEVC 2160p 198 ms).
- Revisione del codice: scritture della cache con nomi temporanei unici e un solo scrittore per voce, traduzione legata alla generazione da cui nasce, annullamento che ferma anche ffmpeg e le richieste HTTP, processi nel Job object creati sospesi, cast che ferma generazione e traduzione, sottotitoli di testo Cyrillic decodificati in cp1251.
- [x] Release e sito aggiornati (0.7.0, 2026-12-18)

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
- Prerequisito dalla fase 2: binding UniFFI per Swift.

- [ ] Progetto Swift + AppKit che usa il nucleo tramite UniFFI
- [ ] Video di mpv in un livello grafico nativo
- [ ] Controlli sovrapposti, barra dei menu, schermo intero nativo
- [ ] Now Playing, Picture-in-Picture, gesti del trackpad
- [ ] Associazione dei formati, firma e notarizzazione
- [ ] AirPlay verso Apple TV e televisori compatibili con le API di sistema (AVKit), riusando server HTTP, tabella di compatibilità e spezzoni HLS della 3.L e della 3.N; DLNA e Google Cast come su Windows

## Fase 5 — Rilascio

- [x] Verificare gli obblighi di licenza di libmpv (LGPL) e FFmpeg
- Informazioni (passo 26): i crediti nel pannello «Informazioni su Lanterna» sono fatti sul Mac (elenco dei componenti dal README delle licenze, pulsanti per la cartella `Licenses` e per `THIRD-PARTY-NOTICES.txt`); resta da verificare il resto degli obblighi.
- Fatti (passo 23): la libmpv dell'app macOS è ora LGPL-2.1 o successiva nel complesso: mpv con `-Dgpl=false`, FFmpeg senza `--enable-gpl`, `--enable-version3` e `--enable-nonfree` (lo script si ferma se configure riporta un'altra licenza), libplacebo e FriBidi LGPL-2.1+, libass ISC, HarfBuzz MIT, FreeType FTL, dav1d BSD-2. Librerie dinamiche separate (sostituibili). Testi delle licenze e README con versioni e URL dei sorgenti in `Contents/Resources/Licenses`. Mancano: sorgenti (o offerta scritta) distribuiti con i binari, crediti nella finestra Informazioni, riga di credito FTL nella documentazione; la libmpv di Windows (build shinchiro) non è stata esaminata.
- Fatto il 2026-12-18: sorgenti corrispondenti pubblicati nella release di servizio `libmpv-sources-1` (i 22 archivi fissati dallo script, verificati con SHA-256, lo script e le istruzioni; 71 MB); `THIRD-PARTY-NOTICES.txt` e `licenses/README.txt` con URL del progetto e del sito, dove sono i sorgenti, offerta scritta valida 3 anni e i componenti scaricati a richiesta (motore whisper.cpp, modelli whisper, llama.cpp, Gemma con i suoi termini d'uso). Entrano nell'installer dalla prossima versione dopo la 0.7.0. Per il Mac resta da fare lo stesso con la sua build.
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
- [x] Passo 20: verifica della fase 6.B nella macchina virtuale, valutazione HDR scritta nella specifica (cosa offrono GNOME e GTK, cosa serve provare su un PC con schermo HDR) e documentazione aggiornata.
  - Nota: provato come un utente nuovo nella VM (Fedora 45, GNOME 51, GTK 4.24.2, mpv 0.41): installazione con `install-local.sh` (dati dell'app messi da parte e rimessi alla fine), avvio dalla panoramica (icona e nome corretti), apertura con `gio open` in una sola istanza, tasti multimediali (play/pausa) e popover multimediale di GNOME (titolo, miniatura, precedente/play/successivo), inibizione (`IsInhibited` 8 e 4 falso in pausa, vero in riproduzione), 360 (trascinamento, bussola, sottotitoli fermi mentre si gira), PiP (ingresso, messaggio Alt+Spazio, «Sempre in primo piano» spuntato dal menu finestra di GNOME, uscita), Orca (Tab nella barra legge «Disattiva audio button», «Volume slider 100 100 percent», «Sottotitoli button», «Schermo intero button», «File precedente button», «Riproduci button», «File successivo button»; Orca fermato e interruttore `screen-reader-enabled` rimesso a false), disinstallazione (restano solo i dati dell'app in `~/.config`, `~/.local/share`, `~/.cache`, per scelta). Nessun difetto da correggere nel codice. Robustezza: 10 minuti di riproduzione con albero accessibile avviato e MPRIS collegato, `playerctl metadata` ogni minuto sempre risposto; descrittori 53-54 per tutto il tempo e RSS fermo a 319 MB (nessuna tendenza); 20 `playerctl open` in rapida successione (e altri 60 in tre giri): in `~/.cache/Lanterna/mpris` resta un solo file, descrittori 53-58 senza crescita; la memoria sale con i cambi di file con il 4K HEVC (319 MB, poi 483, 760, 843, 819 MB e si ferma: probabile buffer dei decodificatori software, non indagato). Valutazione HDR scritta nella specifica (sezione HDR): oggi il tone mapping SDR di mpv, che sul campione 4K HDR10 dà colori corretti; l'uscita HDR vera si prova su un PC con schermo HDR (nuova voce in 6.C). Nel `cargo fmt --check` di `core/` la VM segnala differenze in `core/src/lib.rs` (ordine dei moduli), file non toccato: ignorato; clippy, test (119) e `fmt` di `linux/` puliti.
  - Riferimento della VM a fine 6.B (mediana di 7 prove, percorso predefinito, finestra/caricato/primo fotogramma in ms dall'avvio del processo): `h264-1080p` 3103/6890/8592, `hevc10-hdr10-2160p` 3442/7257/11292, nessun file (solo finestra) 3028. Carico del Mac durante le prove (`uptime`): 6-10 all'inizio, 4-6 alla fine; la VM era molto più lenta del riferimento della 6.A (7-8 volte), quindi i due riferimenti non sono confrontabili. Per escludere una regressione è stato compilato il codice di fine 6.A nella VM e misurato a coppie con quello attuale sullo stesso carico (`h264-1080p`, 4 prove ciascuno): finestra 2591-3255 ms contro 2771-3237 ms, primo fotogramma 6968-8045 ms contro 7157-8471 ms, cioè nessuna differenza misurabile.

### 6.C Distribuzione

- Nella macchina virtuale si fanno pacchetto e integrazione continua; la prova su un PC Linux vero e quella HDR richiedono hardware e restano all'utente.
- [x] Passo 21: pacchetto Flatpak (manifesto per Flathub con runtime GNOME, libmpv e FFmpeg costruiti come moduli, metadati AppStream, licenze installate e mostrate in Informazioni), provato nella macchina virtuale.
  - Nota: manifesto `linux/flatpak/io.github.franz_89.Lanterna.yml` su GNOME 51 (GTK 4.24, libadwaita 1.10) con rust-stable 26.08; moduli costruiti da sorgenti fissate: libass, uchardet, FFmpeg 9.1 (LGPL, tutti i decodificatori, VA-API/Vulkan, dav1d del runtime), libplacebo, libdisplay-info, mpv 0.42 solo libmpv con `-Dgpl=false` (come Flathub fa per mpv e Celluloid: l'FFmpeg del runtime non ha H.264/HEVC); app compilata offline da `cargo-sources.json`. Permessi: ipc, wayland, fallback-x11, dri, pulseaudio, nome MPRIS, `xdg-pictures/Lanterna:create` e `host:ro` (serve per la playlist della cartella e i sottotitoli accanto al video). Il selettore dei file dà comunque un percorso del portale documenti (`/run/flatpak/doc/…`), con cui N/P non funzionava: nuovo `linux/src/portal.rs` che lo riporta al percorso vero con `GetHostPaths` (apertura da dialogo, trascinamento, «Apri con», MPRIS). Licenze in `/app/share/lanterna/licenses/` con il `README.txt` letto da Informazioni. Provato nella VM: stato vuoto, apertura dal dialogo del portale, h264, HEVC 4K, 360, sottotitoli, N/P, Ctrl+S in `~/Pictures/Lanterna`, `playerctl` dall'host, inibizione (vera in riproduzione, falsa in pausa), Informazioni con elenco, apertura delle note e della cartella delle licenze, trascinamento da File, `gio open` nella stessa istanza; decodifica software (VA-API non disponibile nella VM, né nel Flatpak né nativo). `--measure` (h264, 3 coppie alternate): finestra 1839-2232 ms nativo contro 2523-2718 ms Flatpak, primo fotogramma 5029-5320 contro 5012-5431 ms (più 12125 ms alla prima esecuzione a freddo). Per Flathub mancano: screenshot, licenza del progetto, e l'ID `io.github.franz_89.Lanterna` punta a `github.com/franz-89/lanterna`, ora rinominato `lanterna-player` (errori del linter di Flathub).
- [x] Passo 22: integrazione continua su GitHub Actions per x86_64 (compilazione, clippy, test e formato di `linux/`, più la costruzione del Flatpak), senza toccare i flussi esistenti.
  - Nota: `.github/workflows/linux.yml` (PR #80), verde: compilazione, clippy, test e formato in un container Fedora, Flatpak x86_64 con `flatpak-github-actions` nell'immagine GNOME 51 di Flathub; il pacchetto non è caricato come artefatto.
- [x] Passo 23: verifica della fase 6.C (installazione del Flatpak da zero nella macchina virtuale, giro completo, documentazione).
  - Nota: tolta l'installazione di prova e i suoi dati, pacchetto unico `.flatpak` (11 MB) da `flatpak-builder --repo` e `flatpak build-bundle --runtime-repo=<Flathub>`, installato con `flatpak install --user`. Verificati: ricerca di GNOME con icona, `flatpak info` e GNOME Software (nome, sommario, descrizione, OARS; niente screenshot, «Potenzialmente non sicuro» per `host:ro`), «Apri con» di File, stato vuoto, Ctrl+O dal portale con percorso vero, N/P, h264, HEVC 4K, 360 con trascinamento, sottotitoli, Ctrl+S in `~/Pictures/Lanterna`, PiP, schermo intero, impostazioni che restano dopo il riavvio (in `~/.var/app/io.github.franz_89.Lanterna/config/Lanterna/`), `playerctl` dall'host, inibizione vera in riproduzione e falsa in pausa, Informazioni con elenco delle licenze e apertura della cartella, trascinamento da File, `gio open` nella stessa istanza, Orca legge i controlli. `flatpak uninstall` non lascia voci né icone (restano i dati in `~/.var/app`, tolti con `--delete-data`). Accanto all'installazione nativa: stesso ID, quindi la voce nativa nasconde quella del Flatpak finché c'è, e un file aperto con il Flatpak passa all'istanza nativa già aperta col percorso giusto. Specifica e README aggiornati (pacchetto unico, CI, cosa manca per Flathub). Il Flatpak resta installato nella VM.
- [ ] Prova su un PC Linux vero, a cura dell'utente: percorso video ottimizzato (`LANTERNA_VIDEO=offload`), X11 nativo, decodifica hardware, scala frazionaria, pacchetto Flatpak.
- [ ] Uscita HDR vera (da provare su un PC con schermo HDR, vedi la sezione HDR della specifica): stato di colore PQ/BT.2020 su dmabuf in offload (`GdkDmabufTextureBuilder::set_color_state`) e sul percorso GtkGLArea, mpv con `target-trc=pq`, `target-prim=bt.2020` e framebuffer a 16 bit, verifica che GTK segnali la superficie al compositore, scelta di tornare all'SDR se non va

### 6.D Allineamento con Windows

- Chiesto il 2026-12-17: finito lo sviluppo Linux (6.B e la parte della 6.C fattibile nella macchina virtuale), confrontare `initial-development` con l'app Linux e portare su Linux le funzionalità aggiunte a Windows nel frattempo.
- Confronto fatto il 2026-12-17 su `initial-development` alla 0.4.0 (80 commit dopo l'ultimo allineamento). Su Windows sono complete: 3.E audio e altri formati, 3.F aggiornamenti automatici, 3.H dimensione della finestra, 3.I lingue, 3.J installer, 3.L trasmissione alla TV (DLNA), più il salvataggio della posizione alla fine della sessione. 3.N–3.R sono solo progetto anche su Windows: si portano quando Windows li avrà fatti.
- Solo Windows, niente da portare: installer in Rust (3.J), aggiornamenti automatici (3.F: su Linux li fa Flatpak/Flathub, quindi niente interruttore nelle impostazioni), registro e tipi di file di Esplora risorse, SMTC (su Linux c'è MPRIS), regola del firewall di Windows.
- Le tabelle dei testi restano una sola: Linux legge `windows-kit/i18n/*.toml` (stesse chiavi e stessi testi di Windows) e aggiunge le chiavi solo Linux da `linux/i18n/*.toml`. La crate `lanterna-kit` non si usa su Linux perché dipende da Direct2D e dal registro.
- Aggiornamento del 2026-12-18 (Windows 0.7.0): su Windows sono fatte anche la 3.Q (funzioni video), la 3.R (sottotitoli generati e tradotti in locale) e la 3.P; solo la 3.N (Google Cast) non è ancora fatta su Windows e si porta su Linux quando lo sarà.
- [x] Passo 24: unione di `initial-development` in `linux-development`; nucleo e app Linux compilano, test del nucleo passano nella VM.
- [ ] Passo 25: lingue dell'interfaccia (dieci lingue, impostazione Lingua con Automatico, cambio immediato, lingua di sistema da `LANGUAGE`/`LC_ALL`/`LC_MESSAGES`/`LANG`; voci del file `.desktop` e dei metadati AppStream tradotte).
- [ ] Passo 26: audio e nuovi formati (finestra compatta con copertina, schermo intero audio, PiP/360°/anteprime/rapporto d'aspetto/screenshot disattivati, filtri della finestra Apri, `MimeType` audio e video nuovi nel `.desktop`, MPRIS con artista, album e copertina, ripresa audio solo da 20 minuti).
- [ ] Passo 27: dimensione della finestra all'apertura di un video (Metà, Originale, Doppia, Personalizzata) con la riga nelle impostazioni.
- [ ] Passo 28: posizione di ripresa salvata quando la sessione finisce (spegnimento, uscita dalla sessione, `SIGTERM`/`SIGHUP`/`SIGINT`).
- [ ] Passo 29: trasmissione alla TV via DLNA (pulsante, sottomenu, telecomando, qualità, TV ricordate, sottotitoli in SRT; `ffmpeg` del sistema o del Flatpak, codifica VA-API o software; permessi di rete del Flatpak).
- [ ] Passo 30: unione di Windows 0.5.0 e interfaccia 3.O su Linux (menu contestuale riordinato con i sottomenu come Windows, riquadro dei tasti F1 generato dalla tabella dei tasti, finestre di conferma scure).
- [ ] Passo 31: funzioni di uso comune 3.P su Linux (ritardo di sottotitoli e audio salvati per file, dimensione e sfondo dei sottotitoli, ripetizione file e cartella, dispositivo di uscita audio, dialoghi più chiari, file recenti nella schermata vuota e nel menu con l'impostazione, più file trascinati come playlist, impostazioni divise in gruppi).
- [ ] Passo 32: unione di Windows 0.7.0 e funzioni video 3.Q su Linux (riempi lo schermo e rotazione con adattamento della finestra, ripetizione A-B con il tratto sulla barra, deinterlacciamento automatico, ordine casuale e pannello playlist)
- [x] Passo 33: sottotitoli generati e tradotti in locale 3.R su Linux (motore whisper.cpp per Linux, generazione avanti rispetto alla riproduzione, traccia in più, avanzamento, annullamento, traduzione, impostazioni)
- [ ] Passo 34: verifica finale della 6.D nella VM: Flatpak da zero, giro completo a schermo con le funzioni nuove (cambio lingua dal vivo compreso), test, clippy, formato, documentazione.

### 6.E In attesa dell'utente

- Qui finisce tutto ciò che richiede un permesso o un intervento dell'utente (hardware, account, decisioni), così resta traccia e si riprende dopo.
- [ ] Prove su un PC Linux vero e uscita HDR: vedi le ultime due voci della 6.C.

