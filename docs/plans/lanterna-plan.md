# Lanterna — piano di lavoro

- Obiettivo: lettore video desktop veloce e curato, sopra libmpv, con le funzioni che servono alla maggior parte delle persone.
- Architettura (opzione B): nucleo comune in Rust + interfaccia nativa per ogni sistema (Windows, poi macOS in Swift + AppKit). Linux rimandato (eventuale GTK4).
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

### 3.S Video Insta360 (.insv)

- Richiesta del 2026-12-18: aprire i video `.insv` delle videocamere 360 di Insta360 e guardarli come un video a 360° normale, con trascinamento, zoom e bussola di 3.D.
- Cos'è un `.insv`: un MP4 normale (H.265, a volte H.264, audio AAC) con un blocco proprietario in coda. Il blocco finisce con la firma `8db42d694ccc418790edff439fe026bf` e contiene modello, calibrazione delle lenti (`offset_v3`, `offset_v6`, `offset_v8`), giroscopio, esposizione e GPS. La libmpv lo apre già, ma mostra un solo obiettivo come cerchio fisheye, e `.insv` non è tra le estensioni riconosciute.
- Disposizioni da riconoscere al caricamento:
  - un file con due tracce video, una per obiettivo (X4, X4 Air, X5, X6);
  - due file per registrazione, `_00_` e `_10_` (ONE X, X2, X3 a 5,7K e oltre);
  - un file solo (X2, X3 sotto 5,7K): disposizione da verificare con un file vero;
  - `.lrv`: anteprima a bassa risoluzione con i due cerchi affiancati nello stesso fotogramma (ordine invertito su X4).
- Le registrazioni lunghe sono divise in parti, collegate dal riferimento alla "prima parte" nel blocco finale.
- Proposta: unire i due obiettivi in un'immagine sola con `lavfi-complex` di mpv (`hstack` delle due tracce, oppure della traccia del file `_10_` caricato come `external-file`), poi disegnare con uno shader GLSL "doppio fisheye → prospettica" sulla GPU, accanto a quello equirettangolare di 3.D. Niente conversione intermedia in equirettangolare né filtro `v360` sulla CPU.
- Rischio principale: `hstack` lavora sulla CPU, quindi i fotogrammi decodificati in hardware vanno copiati in memoria (`hwdec=auto-copy`). Con due flussi 3840×3840 a 30 fps sono circa 1,3 GB/s. Si misura per primo. Se è troppo lento: unione sulla GPU se la build di FFmpeg ha un filtro adatto (Vulkan), altrimenti anteprima `LRV` o avviso (vedi la decisione più sotto).
- Calibrazione: senza, campo visivo fisso di circa 200–205° per lente e cucitura visibile. Con `offset_v3` (k1 k2 k3 p1 p2 ξ per lente) la cucitura migliora. Riferimento per leggere il blocco finale: `telemetry-parser` di AdrianEddy (autore di Gyroflow); verificarne la licenza prima di usarlo come dipendenza.
- Fuori da questa fase: stabilizzazione FlowState e livellamento dell'orizzonte col giroscopio, esportazione in equirettangolare, foto `.insp`, cucitura durante la trasmissione alla TV (si trasmette il file così com'è). macOS riusa riconoscimento e shader del nucleo.
- Le informazioni sui modelli diversi dalla ONE X2 vengono da ricerche sul web, non da file veri.
- File dell'utente (`C:\Users\frazz\Desktop\360\INSV`, da non modificare né copiare nel repo): 13 registrazioni di una Insta360 ONE X2 in modalità 5,7K, tutte in coppia `_00_`/`_10_`, più le anteprime `LRV_..._11_...insv`.
  - Ogni file: una traccia H.264 Main 2880×2880 a 25 fps (`yuvj420p`) e una traccia audio AAC 128 kb/s; anche `_10_` ha l'audio. Durate uguali a meno di 40 ms. Nessuna rotazione nei metadati.
  - Il blocco finale (versione 3) c'è solo in `_00_` e nell'anteprima: `_10_` non ce l'ha, quindi modello e calibrazione si leggono sempre dal file `_00_`.
  - Calibrazione testuale nel blocco finale, per esempio `2_1482.470_1513.140_1518.280_0.492_-1.413_-178.142_1482.010_4550.000_1515.690_-0.543_-1.860_-0.179_6080_3040_...`: per ciascuna lente raggio, centro x, centro y e tre angoli, più la dimensione dello spazio di calibrazione (6080×3040). Il terzo angolo meno 90° è la rotazione della lente; il centro della seconda lente è spostato in x nello spazio del sensore. Il roll di circa −178° spiega l'immagine capovolta.
  - Anteprima `LRV`: 736×368, i due cerchi affiancati nello stesso fotogramma, capovolti.
  - Le registrazioni oltre 4 GB (fino a 5 GB) non sono divise in parti: con questa camera l'unione delle parti non serve.
  - Carico stimato per l'unione sulla CPU: due flussi 2880×2880 a 25 fps, circa 0,6 GB/s di copie, molto meno del caso 3840×3840.
- Calibrazione negli altri modelli (stesso blocco finale, versione 3, firma scritta in ASCII alla fine del file): `Insta360 X5` `v0.8.50_build1*p2_2646.039_2688.390_2703.290_0.372_-0.441_90.142_2651.758_8078.340_2692.770_-0.361_-0.363_89.439_10752_5376_...`; `Insta360 OneRS` `...*o2_1632.300_1605.970_1629.610_-0.045_-0.138_179.385_..._6528_3264_...`; `Insta360 X3` `...*p2_2886.200_2971.070_3001.140_0.050_-0.146_90.082_..._11904_5952_...`. Sei valori per lente (raggio, centro x, centro y e tre angoli) più la dimensione dello spazio di calibrazione; la lettera iniziale (`o`, `p`, `q`) non dipende dal modello: è il byte di lunghezza del campo protobuf. Seguono varianti estese `2_...` con altri coefficienti di distorsione.
- DJI Osmo 360 `.osv`: niente blocco Insta360. I metadati sono protobuf (`dvtm_oq101.proto`, "Osmo 360") nelle tracce dati `djmd`: la calibrazione delle lenti è nel primo campione, l'assetto (quaternioni a 1 kHz) in ogni campione (vedi 3.T).

- [x] Analizzare i file dell'utente (ONE X2): tracce, risoluzioni, audio, blocco finale, calibrazione, anteprima
- [x] Procurarsi un `.insv` a due tracce in un file solo (X5, in `C:\WebDev\campioni-360`) e annotarne le stesse cose
- [ ] Procurarsi una registrazione Insta360 divisa in parti, se esiste
- [x] Versioni brevi e piccole dei file di prova in `samples/insta360/` tramite `tools/make-samples.sh` e `tools/inject-insta360.py`, generate da zero (coppia, due tracce, anteprima affiancata, gemello mancante)
- [x] Prova di fattibilità usa e getta a 5,7K (ONE X2, coppia di file): `external-files` col file `_10_` e `lavfi-complex=[vid1][vid2]hstack[vo];[aid1]anull[ao]` danno un fotogramma 5760×2880 fluido. Esito: unione sulla CPU con `hwdec=d3d11va-copy`
  - Senza unione (solo `_00_`, d3d11va): primo fotogramma 0,12 s, 0 persi, CPU 1,4% di un core, 280 MB
  - Unione con `d3d11va-copy`: primo fotogramma 0,43 s, 0 fotogrammi persi in 30 s, A/V allineati, CPU 53% di un core (4,4% della macchina), 734 MB; salti nel video in 0,2–0,4 s
  - Unione con decodifica software: 0 persi ma 2,4 core e 1 GB; con `auto-safe` mpv ripiega da solo su `d3d11va-copy` (i fotogrammi hardware non entrano in `hstack`)
  - Con il grafo attivo `hwdec-current`, `decoder-frame-drop-count` e `container-fps` non sono disponibili: il codice non deve contarci
  - I cerchi escono ruotati di circa 90° e la lente `_00_` è a sinistra: lo shader deve applicare gli angoli della calibrazione
- [x] Ripetere la prova sui campioni scaricati in `C:\WebDev\campioni-360` (fuori dal repo, fonti e licenze in `SOURCES.md`)
  - Fluidi, 0 fotogrammi persi: ONE RS 1-inch (coppia 3072² H.264 24 fps, 51% di un core, 821 MB), X3 (coppia 2880² H.264 30 fps, 57%, 746 MB), GoPro MAX `.360` (due tracce 4096×1344 HEVC unite con `vstack`, 32%, 410 MB)
  - Non fluidi: X5 e DJI Osmo 360 (due tracce HEVC 3840×3840 25 fps in un file solo): circa 200–270 fotogrammi persi in 24 s e audio fino a 6 s avanti, con o senza decodifica hardware. Nessun rimedio provato aiuta (ridurre a 2880, thread del decodificatore, `d3d11va` senza copia)
  - Causa: su questo PC (Radeon RX 6700 XT) la scheda video decodifica le due tracce a circa 1,2 volte il tempo reale anche senza copiare i fotogrammi (8,2 s per 10 s di video con `ffmpeg -hwaccel_output_format d3d11`). Il margine è troppo piccolo per copia, unione e disegno
  - Un obiettivo solo del X5 (`vid=1`) è fluido
- Abbassare la risoluzione secondo la potenza del PC non alleggerisce la decodifica: H.265 si decodifica sempre a piena risoluzione (ridurre a 2880 dopo la decodifica non ha aiutato) e il X5 ha solo fotogrammi I e P (2 I ogni 100), quindi non si possono saltare fotogrammi senza perdere tutti quelli fino al fotogramma chiave successivo (solo i chiave: 0,5 fps)
- Decisione dell'utente (2026-12-18): niente versione leggera preparata in sottofondo e niente vista con un obiettivo solo. Ogni `.insv` si vede sempre come panoramica a 360°, mai come due cerchi affiancati, anteprima `LRV` compresa.
- [x] Video 8K a due tracce (X5, Osmo 360) quando la decodifica non regge: controllare per tutta la riproduzione se tiene il passo (avanzamento e ritardo A/V sugli ultimi 3 s, ignorando avvio, salti, pausa e cambi di velocità; il X5 regge per 3–16 s e poi rallenta). Se non regge e c'è l'anteprima `LRV` accanto, si passa a quella a 360° con un avviso, nello stesso punto e con la stessa vista; altrimenti il file intero resta a 360° con un avviso che sul PC può andare lento
- [x] Indagare l'unione sulla GPU senza copie (FFmpeg con Vulkan e filtri Vulkan, oppure seconda texture in uno shader libplacebo): utile solo se la decodifica stessa regge; provare anche su schede NVIDIA e Intel
  - Esito: il limite non era la copia ma il percorso `d3d11va-copy` della libmpv, che dopo 3–16 s scende a circa 0,4× anche con `vo=null`. FFmpeg da solo decodifica, copia e unisce il X5 sulla CPU a 1,37× per tutto il file; tutto sulla GPU con Vulkan (decodifica e unione con il filtro `libplacebo`) fa 1,30×, cioè lo stesso limite della decodifica
  - Correzione: i file uniti usano `hwdec=d3d12va-copy,auto-copy-safe`. X5 con la libmpv e `gpu-next`: 1,00×, 0 fotogrammi persi, A/V allineati, e nell'app nessun avviso di lentezza; X3, ONE RS e ONE X2 invariati (1,00×, 0 persi). Senza D3D12 video (e su macOS) si ricade su `auto-copy-safe`
  - Seconda texture nello shader: impossibile senza modificare mpv (gli hook vedono solo i piani del fotogramma corrente). Vulkan: FFmpeg 9 non ha `hstack_vulkan`, la mappatura d3d11→Vulkan non esiste e il disegno dovrebbe passare tutto a `gpu-api=vulkan`; nessun guadagno sul X5. D3D11: nessun filtro per affiancare, servirebbe un filtro nostro in FFmpeg
  - Resta lento il DJI Osmo 360 (due HEVC 10 bit 3840²): decodifica 1,6× ma copia e unione sulla CPU 0,8×. Solo per file a 10 bit come questo servirebbe un'unione senza copie (filtro d3d11 nostro); non provato su schede NVIDIA e Intel
- [x] Confrontare con Insta360 Studio 6.1.2 sullo stesso PC: neanche Studio riproduce fluido il file X5 a 8K. Decodifica le due tracce a piena risoluzione sulla scheda video (decodificatore video all'83% di media, picchi al 100%) e va al rallentatore, circa 0,5 volte il tempo reale (~12 fps); non crea anteprime né file in cache. Il limite è la decodifica di questa scheda, non Lanterna: un avviso chiaro e una vista ridotta fluida sarebbero già meglio di Studio
- [x] Nucleo: leggere il blocco finale Insta360 (firma, indice dei record, modello, calibrazione testuale), con test su campioni e su file troncati o danneggiati; un blocco illeggibile non impedisce mai l'apertura (`core/src/insta360.rs`)
- [ ] Nucleo: leggere anche prima parte, `pano_record_type` e coefficienti di distorsione `offset_v3`
- [x] Nucleo: riconoscere la disposizione (due tracce, coppia di file, anteprima affiancata), trovare il file gemello `_10_` partendo da `_00_` e viceversa, nuovo tipo di proiezione "doppio fisheye" in `projection.rs`
- [x] Nucleo: configurare mpv per unire i due obiettivi (tracce o file gemello) e tornare alle impostazioni normali al file successivo; aprendo `_10_` si apre la coppia come `_00_`
- [x] Nucleo: shader doppio fisheye → prospettica con campo visivo, ordine e rotazione per lente e fusione morbida nella zona di sovrapposizione, dalla calibrazione testuale (lente equidistante), altrimenti valori predefiniti
- [ ] Nucleo: unire le parti di una registrazione lunga in un'unica linea del tempo (playlist EDL di mpv), condiviso con i capitoli GoPro e DJI di 3.T
- [x] Formati: `insv` tra le estensioni video (`core/src/formats.rs` e test sui conteggi), finestra Apri, associazioni dell'installer, `setup/testdata/inno-registry.txt`, `docs/core-spec.md` e conteggio sul sito
- [x] Playlist della cartella: una registrazione compare una volta sola (nascondere `_10_` quando c'è `_00_`, e l'anteprima `LRV_..._11_...insv` o `.lrv` quando c'è l'originale; l'anteprima da sola si apre comunque, a 360° come l'originale)
- [x] Miniature della barra di avanzamento: ritaglio dritto di un obiettivo, non i due cerchi
- [x] Windows: trascinamento, zoom, bussola e voce di menu di 3.D anche per il doppio fisheye; avviso chiaro se manca il file gemello (la panoramica mostra solo la metà dell'obiettivo presente, il resto nero)
- [x] Verifica: test e clippy; prova nell'app con file veri (ONE X2, X3, ONE RS, X5, anteprima LRV) e video normali dopo un `.insv`; X3 e ONE X2 a piena velocità senza fotogrammi persi, X5 con avviso dopo il rallentamento
- [x] Sistemare i punti minori rimasti dalla revisione finale (anteprima LRV che non si apre, avviso in ritardo sul file successivo, letture di file sul thread degli eventi, trasmissione durante l'anteprima, file a due tracce con una lente inutilizzabile, calcoli doppi nello shader, aggiustamenti per camera legati anche al modello, campioni deterministici, lettura anticipata del X5)
- [x] Avvisi con icona: triangolo giallo per gli avvisi, cerchio rosso per gli errori (file che non si apre, ecc.); avvisi ed errori restano 8 s. Prova sul X5: nessuna opzione di cache o lettura anticipata aiuta, il limite è la copia dei fotogrammi dalla scheda video (una traccia: 0,46× con copia, 1,0× senza)
- [x] Livellare l'orizzonte con un raddrizzamento fisso dall'accelerometro (primi 10 s), voce "Raddrizza orizzonte" nel menu 360, attiva di default: verificato su X5, ONE X2 e ONE RS 1 pollice (anteprima LRV compresa)
- [x] Raddrizzamento per X3 e X4: assi del sensore verificati su video inclinati (X3: avanti e destra invertiti rispetto al X5; X4 come il X5), corretta anche la posizione delle lenti del X4 (calibrazione in spazio 8000×6000)
- [x] Raddrizzamento continuo per i video in movimento (moto, bici, a mano): orientamento fotogramma per fotogramma da giroscopio e accelerometro; quello fisso dei primi 10 s non basta e su questi video non si attiva. Fatto per X3, X4 e ONE RS 1 pollice (giroscopio verificato sui video veri); ONE X2 aggiunto dopo (2026-12-18): giroscopio in rad/s sugli assi dell'accelerometro, provato su cinque registrazioni a mano dell'utente (gli assi propri vincono su tutte le 48 permutazioni, con margine 1,58–2,25 su quattro e 1,24 su una; scala migliore esattamente rad/s su tutte; da 1,7 a 3,6 volte meglio che senza giroscopio) e verificato nell'app a confronto col raddrizzamento spento. Il X5 resta col raddrizzamento fisso: nessun X5 originale a mano o inclinato trovato in rete (cercati Gyroflow, telemetry-parser, 360rumors, Bennetts, mirame360, Zenodo, archive.org)
- [x] Al posto della bussola, nei video a 360° una piccola sfera con i tre assi (rosso destra, verde su, blu avanti con la N) che mostra dove si guarda
- [ ] Release e sito aggiornati

### 3.T Altri formati delle videocamere

- Richiesta del 2026-12-18: valutare i formati "strani" più diffusi oltre a Insta360 (GoPro, RED e simili). Le voci sotto sono in ordine di quante persone li incontrano; quali fare e in che ordine si decide con l'utente prima di iniziare.
- Già coperti: molte estensioni sono già riconosciute (`.mts`, `.m2ts`, `.tod`, `.mxf`, `.wtv`, `.dvr-ms`, `.dav`, `.lrv`, `.vob`), e gpu-next di mpv gestisce già HDR, HLG e lo strato base Dolby Vision. Mancano `.360` (GoPro MAX), `.lrf` (anteprime DJI) e `.mod` (videocamere JVC); `.osv` (DJI Osmo 360) è fatto.
- Esclusi per un lettore gratuito per tutti: RED `.r3d`, ARRIRAW `.ari`, Canon `.crm`, Sony X-OCN. Servono SDK proprietari con licenze di ridistribuzione non chiare, e chi li usa lavora con programmi professionali. Blackmagic `.braw` solo se l'SDK gratuito si può ridistribuire. ProRes RAW è letto da FFmpeg 8: verificare la versione inclusa.
- Le voci segnate "da verificare" vengono da ricerche rapide sul web, non da prove.
- File di prova scaricati il 2026-12-18 in `C:\WebDev\campioni-formati` (fuori dal repo, fonti in `SOURCES.md`): AVCHD `.mts` (Canon e Sony), JVC `.mod`, RED `.r3d`, GoPro singoli con GPMF (HERO5, HERO8, HERO10, MAX). Non trovati in rete senza account: GoPro e DJI divisi in capitoli, video in log, foto in movimento, video spaziali iPhone, `.braw`, ARRIRAW, Canon `.crm`

- [ ] Decidere con l'utente quali voci fare e in che ordine
- [ ] Registrazioni divise in capitoli (GoPro `GX01xxxx`/`GX02xxxx`, DJI `_001`/`_002`, Insta360): riconoscerle nella cartella e riprodurle come un unico video con una sola linea del tempo (EDL di mpv)
- [ ] GoPro MAX `.360`: due tracce in proiezione EAC (cubo equi-angolare), shader EAC con la stessa unione delle tracce di 3.S; orientamento dalla traccia GPMF (da verificare)
- [ ] Video in log (DJI D-Log e D-Log M, Sony S-Log, Panasonic V-Log, Apple Log): voce per correggere i colori verso Rec.709 con una LUT; licenze delle LUT dei produttori da verificare
- [ ] AVCHD: aprire la cartella `BDMV` e unire le clip spezzate; aggiungere `.mod`
- [ ] Foto in movimento: Live Photo iPhone (`.mov` accanto a `.heic`) e foto Samsung e Google con video incorporato (`.jpg` con MP4 in coda): riprodurre la parte video
- [x] DJI Osmo 360 `.osv` a 360°: le due tracce (HEVC 10 bit 3840², una per obiettivo, nessun blocco Insta360) si uniscono come un `.insv` a due tracce e si guardano con lo shader doppio fisheye di 3.S, con obiettivi nominali (200°), senza raddrizzamento dell'orizzonte; `osv` tra le estensioni video, installer e `docs/core-spec.md`; campione sintetico `samples/insta360/CAM_20990101000000_0001_D.OSV` e test. Verificato nell'app sul file vero: panoramica unita, vista iniziale sull'obiettivo della traccia 0 (verso chi guida, nel campione)
  - Su questo PC l'Osmo 360 non regge: mpv tiene l'orologio e l'audio al passo scartando fotogrammi (circa 11 al secondo), quindi avanzamento e ritardo A/V non bastavano a vederlo. Il controllo della velocità di 3.S conta ora anche i fotogrammi scartati (`frame-drop-count`, troppo lento se ne cadono in più di metà degli intervalli degli ultimi 3 s): l'avviso arriva dopo circa 6 s; X5 e ONE X2 senza avvisi
- [x] DJI Osmo 360: cucitura con la calibrazione vera e obiettivo "davanti"
  - La calibrazione è nel primo campione della traccia dati `djmd` (protobuf `dvtm_oq101`, `StreamMeta` campo 6 `PanoDewarpParams`): per lente focale, centro, polinomio in θ (k1–k5) e tre angoli. Riferimento per i nomi dei campi: telemetry-parser di AdrianEddy (MIT/Apache), codice nostro (`core/src/dji.rs`)
  - Lo shader accetta ora il polinomio in θ per lente (tutto zero = equidistante come prima). Il verso degli angoli DJI è stato trovato misurando la cucitura sul file vero: errore nella zona di sovrapposizione da 22,0 (lenti nominali) a 14,1, e ±0,75° su imbardata o rollio della lente posteriore lo riportano a 16–19
  - La lente "davanti" (imbardata ≈ 0°) è sulla traccia 1: la vista parte da lì, e la miniatura ritaglia quella lente. Verificato nell'app e con lo shader vero guardando la cucitura di lato
- [x] DJI Osmo 360 II (e Osmo 360 Air, Avata 360, stesso schema `wa530`): calibrazione al campo 5 di `StreamMeta`, lente davanti sulla traccia 0; verificato nell'app su un file vero (`campioni-360/dji-osmo360-ii`)
- [ ] DJI Osmo 360 e 360 II: raddrizzamento dell'orizzonte. Il 360 II salva anche le letture grezze di giroscopio (rad/s) e accelerometro (g), già lette da `dji::read_motion`; l'unico file 360 II trovato è una moto diritta su strada piana (gravità sempre sull'asse z del sensore), quindi gli assi orizzontali non si possono verificare. I dati di movimento si leggono (`dji::read_motion`: circa 40 quaternioni d'assetto per fotogramma a 1 kHz, già fusi dalla camera, e la velocità angolare ricavata da quelli; l'Osmo 360 non salva letture grezze di giroscopio e accelerometro, e `camera_acc` è l'accelerazione senza gravità). Non attivato: nel campione l'assetto dei primi 4 s indica 20° di inclinazione che l'immagine non mostra, e dopo dà circa 5° contro i circa 2° visibili sui pali, quindi la corrispondenza fra assi del sensore e vista non si può verificare. Serve un video Osmo 360 inclinato con chiarezza
- [ ] Anteprime DJI `.lrf` (estensione, disposizione e passaggio all'anteprima quando l'`.osv` non regge): serve un file vero. Nessun `.lrf` pubblico trovato il 2026-12-18 (Gyroflow, telemetry-parser, pagine DJI, mirame360, Zenodo, archive.org, Reddit)
- [ ] Video spaziali iPhone (MV-HEVC): almeno la vista base; vista stereo se FFmpeg la decodifica (da verificare)
- [ ] Blackmagic `.braw`, solo se l'SDK si può ridistribuire gratuitamente
- [ ] Avviso chiaro per i RAW non supportati (`.r3d`, `.ari`, `.crm`) al posto di un errore generico

### 3.U Traduzione automatica dei sottotitoli

- Richiesta del 2026-12-18: se i sottotitoli mostrati sono in una lingua diversa da quella scelta, Lanterna propone la traduzione con IA; con l'opzione attiva la fa da sola e mostra la traccia tradotta, l'originale resta selezionabile.
- Design approvato: `docs/superpowers/specs/2026-12-18-auto-translate-subtitles-design.md` (leggerlo prima di ogni passo; le decisioni prese dopo la revisione sono nella sezione "Calls made after the builder check").
- Architettura: la decisione sta in funzioni pure in `windows/src/speech/auto.rs` con test; lo stato per file e il flusso in `windows/src/app/auto_translate_ui.rs`; i dialoghi bloccanti girano su un thread e rispondono con eventi, come oggi.
- Le scelte dell'utente si segnalano esplicitamente: menu `Action::Subtitle` (`menu_ui.rs`), tasto `S` (`cycle_subtitles` in `app.rs`) e modalità sottotitoli nelle impostazioni chiamano `auto_user_chose_subtitle()`; le selezioni di Lanterna passano da `swap_track`, che non scrive `FilePrefs`.
- Comandi di verifica: `cargo test --workspace` e `cargo clippy --all-targets` senza avvisi; le prove dell'interfaccia mandano messaggi alla finestra e la catturano, senza input globale.
- Testi nuovi (it.toml è il riferimento; le altre nove lingue le traduce Codex): `translate_ask_text` con `{source}` e `{target}`, `translate_ask_yes`, `translate_ask_no`, `translate_ask_never`, `setting_translate_auto`, `setting_translate_auto_hint` (avverte del credito dei servizi online), `translate_working` ("Traduzione dei sottotitoli…").

- [x] Logica pura in `windows/src/speech/auto.rs`, con test
  - `known_language(tag: Option<&str>) -> Option<&str>`: `None` per tag assente, vuoto, `und`, `mis`, `mul`, `zxx`.
  - `needs_translation(&Need) -> bool` con `Need { selected_lang: Option<String>, selected_is_text: bool, other_langs: Vec<Option<String>>, target: String, available: bool }` (`available` = file locale e niente TV): vero solo con le quattro condizioni del design.
  - `decide(&Inputs) -> AutoAction` con `AutoAction { Nothing, Ask, Start }` e `Inputs { needed, option_on, never_ask, engine_ready, dialog_open, file: FileState }`, `FileState { asked, declined, took_over, started }`: Ask solo a opzione spenta, mai due volte per file, mai con un dialogo aperto; Start solo a opzione accesa e motore pronto; niente dopo `took_over`.
  - `position_covered(covered: &[(f64, f64)], position: f64) -> bool` con la tolleranza `planner::GAP_EPS`.
  - Test: tag sconosciuti, stessa lingua con codici diversi (`eng`/`en`), traccia nella lingua di destinazione già presente, sottotitoli a immagini, "No" e "Non chiedere più", motore non pronto con opzione accesa (nessun Ask), posizione al bordo di un tratto.
- [x] Impostazioni nel nucleo: `translate_auto: bool` e `translate_never_ask: bool` in `core/src/settings.rs`, entrambi `false` in `for_language`; test che il file salvato e riletto li conservi e che un file vecchio senza i campi si legga con `false`
- [x] Finestra di conferma con casella "Non chiedere più"
  - `confirm::show_with_check(owner, text, buttons, check: &str) -> windows::core::Result<(bool, bool)>` (risposta, casella) e `dialogs::ask_with_check(...) -> (bool, bool)` con ripiego senza casella su `MessageBoxW`; nuovo `Buttons::Translate` con etichette `translate_ask_yes` / `translate_ask_no`.
  - La casella sta tra il testo e i pulsanti in `Layout`; il Tab passa per tre fermate; Spazio cambia la casella.
  - Test del layout (casella sotto il testo, sopra i pulsanti, finestra più alta di `BUTTON_H` più la casella); prova visiva catturando la finestra.
- [x] Motore pronto senza dialoghi
  - `engine_ready(engine, gpu: Option<Gpu>, missing_local: bool, online_usable: bool, notice_ok: bool) -> bool` in `auto.rs`, con test; la GPU si rileva una volta per sessione su un thread (`TranslateEvent::Gpu(Gpu)`), finché non è nota il motore locale non è pronto.
  - L'avvio automatico non passa dal ramo di `translate_launch` che apre `translation_setup`.
- [x] Flusso domanda e avvio in `windows/src/app/auto_translate_ui.rs`
  - `auto_check()` chiamato da `on_loaded`, da `on_state` (dopo `translate_state`) e quando la traccia generata ottiene la lingua (`SpeechEvent::Track` e `Cached`); applica `decide`.
  - Ask: thread con `dialogs::ask_with_check`, risposta come `TranslateEvent::AutoAnswer { path, yes, never }`. No: `declined` per il file; casella spuntata: `translate_never_ask = true` salvato.
  - Sì (e accensione dalle impostazioni): `translate_auto = true` salvato e avvio con il segno `enabling`. `Finished` con `Declined`, `Cancelled` o `Failed(Download)` di una corsa `enabling`, o `SetupDone(None)` mentre `enabling`, riportano `translate_auto = false` e salvano. Motore locale senza scheda dedicata: si apre `translation_setup` e, se completato, il motore diventa `Online`.
  - Fermare a mano una traduzione automatica (menu Traduci) segna `took_over` per il file: nulla riparte né si riseleziona fino al prossimo caricamento.
  - Test sulle transizioni dello stato per file che non richiedono la finestra (funzioni in `auto.rs`).
- [x] Nascondere l'originale durante l'attesa
  - `Player::set_subtitle_visibility(&self, visible: bool) -> Result<()>` in `core/src/player.rs` (proprietà `sub-visibility`, nessuna scrittura in `FilePrefs`), rimessa visibile a ogni caricamento di file; test d'integrazione che legge la proprietà.
  - All'avvio automatico: nascosta; a `TrackAdded` con id della traccia tradotta: selezionata via `swap_track` e di nuovo visibile; a `Finished` non riuscito, annullamento o `auto_user_chose_subtitle()`: visibile subito, `took_over` per il file, la traccia tradotta arriva senza selezione.
- [x] Traduzioni già salvate all'apertura
  - `translate::check_cache(dirs, media, target, source_tag) -> Option<PathBuf>` su un thread, evento `TranslateEvent::Cached { path, srt, target }`; per le tracce del video il tag si ricava come in `translate_resolve_source` (`e<ff_index>` o `file_tag`), per i generati dalla chiave della voce generata quando compare.
  - La traccia si aggiunge sempre, selezionata solo con l'opzione accesa (e poi riprende la traduzione di ciò che manca); conta come traccia nella lingua di destinazione per la domanda.
  - Test con una cache finta in una cartella temporanea, come in `translate.rs`.
- [x] Indicatore "Traduzione dei sottotitoli…"
  - Il worker manda `TranslateEvent::Covered { session, ranges }` a ogni passo; l'indicatore si vede se una traduzione automatica è in corso e `position_covered` è falso.
  - Nuova `Glass` in `ui/scene.rs` con anello che gira e testo `translate_working`, alimentata da `Ui::set_working(Option<&str>) -> bool`; timer suo (circa 30 fps) solo mentre è visibile.
  - Posizione: in basso al centro, sopra la zona dei sottotitoli (`bar_top_inset_px` quando i controlli sono visibili), lontano da bussola e OSD; in Picture-in-Picture solo se non sta stretto. Decidere guardandolo con catture.
- [x] Impostazioni: `RowId::TranslateAuto = 20`, interruttore dopo `TranslationService` con il suggerimento sul credito (verificare che le righe a interruttore disegnino il suggerimento, altrimenti aggiungerlo); accenderlo con il motore non pronto avvia lo stesso flusso del "Sì"; aggiornare le liste dei test di `rows_for`
- [x] Testi nelle dieci lingue (Codex, poi `cargo build` che controlla chiavi e segnaposto)
- [x] Verifica: test e clippy; prove reali con un video con sottotitoli inglesi incorporati, uno con sottotitoli generati in inglese e uno già in italiano (nessuna domanda); domanda, "No", "Non chiedere più", "Sì" con configurazione annullata (opzione di nuovo spenta); nessun sottotitolo originale visibile durante l'attesa; indicatore dopo un salto avanti; riapertura con traduzione già salvata
  - Prove del 2026-12-18 sui primi 30 minuti di 21, 300 e 1917 (copie locali, il NAS resta intatto): tutte superate. Download dei modelli di traduzione 2,5 GB in 52 s; dal "Sì" alla prima riga italiana circa 83 s compreso il download, 7,5 s con il modello già presente; 30 minuti di film tradotti in circa 100 s; sottotitoli generati e poi tradotti: prima riga italiana a 9,8 s. `FilePrefs` non toccate dalle selezioni automatiche.
  - Da guardare: a ogni gruppo tradotto la traccia viene tolta e rimessa (già così per la traduzione a mano), per circa 5 ms nessun sottotitolo è selezionato; nelle catture non si vede.
- [x] Documentazione: `docs/windows-app-spec.md` (traduzione automatica) e `docs/verifiche-utente.md` per le prove sui film veri
- Nota del 2026-12-18: 3.V sostituisce di 3.U tutto ciò che riguarda i servizi online, la chiave, il credito e il passaggio a `Online` su un PC senza scheda dedicata; i passi spuntati qui sopra descrivono lo stato di allora.

### 3.V Modelli di traduzione Hy-MT3, verifiche del PC e traduzione solo locale

- Richiesta del 2026-12-18: la traduzione diventa tutta locale e si adatta al PC. Lanterna legge scheda grafica (nome, tipo, memoria) e processore, sceglie il modello migliore, lascia scegliere da un elenco chiuso e non manda mai testo fuori dal PC; i servizi online (OpenAI, Gemini, Claude, Ollama, LM Studio, altro) spariscono.
- Design approvato: `docs/superpowers/specs/2026-12-18-translation-models-design.md` (leggerlo prima di ogni passo; le decisioni dopo la revisione sono in "Calls made after the builder check"). `translate_auto` e `translate_never_ask` sono di 3.U e non sono mai stati rilasciati (0.7.1 non li ha): nessuna migrazione per "vecchi utenti online"; i file vecchi devono solo leggersi, ignorando i campi online.
- Decisione del 2026-12-18 (utente): i servizi online, `TranslationEngine` e la voce Gemma si tolgono anche dal nucleo. Il ramo non pubblicato `linux-development` li usa ancora (`linux/src/speech/form.rs`, `linux/src/speech/translate.rs`): andrà adattato quando i rami si riuniscono.
- Architettura: decisioni pure e testate in un nuovo `windows/src/speech/models.rs` (`choose`, requisiti del processore, calibrazione); lettura hardware in `windows/src/speech/gpu.rs` con le parti pure separate dalle chiamate di sistema; flusso in `app/auto_translate_ui.rs` e `speech/translate.rs`.
- Dispositivo: quello scelto dalla lettura è usato da `llama-server` (b13435) e `whisper-server` (v1.9.6) con la variabile `GGML_VK_VISIBLE_DEVICES=<indice Vulkan>` (presente nelle `ggml-vulkan.dll` di entrambi; il `-dev N` di whisper e il `--device Vulkan<N>` di llama usano la numerazione ggml, che può differire). Percorso processore: `llama-server` con `-ngl 0 --device none`, `whisper-server` con `-ng`, e la variabile rimossa dall'ambiente del figlio (altrimenti eredita quella del padre).
- Heap: nessun crate Vulkan; `gpu.rs` carica `vulkan-1.dll` con `libloading` e dichiara i tipi a mano. Si aggiunge `vkGetPhysicalDeviceMemoryProperties` (520 byte, `memoryHeapCount` a 260, `memoryHeaps[16]` a 264 da 16 byte, `size: u64` + `flags: u32`, `VK_MEMORY_HEAP_DEVICE_LOCAL_BIT = 1`) e `deviceName` (256 byte a offset 20). Win32 (feature già attive): `GlobalMemoryStatusEx`, `IsProcessorFeaturePresent(PF_AVX2_INSTRUCTIONS_AVAILABLE)`, `std::thread::available_parallelism`, nome CPU da `HKLM\HARDWARE\DESCRIPTION\System\CentralProcessor\0\ProcessorNameString`.
- Valori del design: Accurato (7B) sceglibile con scheda dedicata ≥ 7,5 GiB; Leggero (1,8B) su dedicata ≥ 2 GiB, altrimenti sul processore se il controllo passa; Automatico = 7B su GPU con heap ≥ 10 GiB, poi 1,8B su GPU, poi 1,8B su CPU, poi non disponibile; integrate = "nessuna scheda" per la traduzione; "Generati: Accurato" non sceglibile senza scheda o con heap < 2 GiB. Requisiti prima del download (solo CPU): AVX2, ≥ 4 logici, ≥ 4 GiB RAM, ≥ 2 GiB disponibili. Calibrazione (solo CPU): 10 righe inglesi fisse, ≤ 20 s.
- Verifica: `cargo test --workspace` e `cargo clippy --all-targets` senza avvisi; prove dell'interfaccia con messaggi alla finestra e cattura, senza input globale. Ogni passo lascia l'area compilabile e i test verdi; il comportamento visibile cambia solo dal passo 6 (il passo 8 attiva il resto).
- Testi: `windows-kit/build.rs` rifiuta lingue con chiavi, segnaposto o numero di `?` diversi da `it.toml`. Ogni passo che aggiunge, toglie o cambia chiavi lo fa nelle dieci lingue insieme (nelle otto diverse da it/en provvisoriamente in inglese; le traduce il passo 9). Chiavi nuove (nomi indicativi): `setting_graphics_card`, `graphics_card_value` (`{name}`, `{size}`), `graphics_card_none`, `graphics_card_reading`, `setting_translation_model`, `translation_model_auto/_light/_accurate`, `translation_model_hint_*`, `translation_needs_gpu` (`{size}`), `setting_processor_check`, `processor_check_value` (`{secs}`, `{result}`), `processor_check_ok/_slow/_never/_run`, `translation_cpu_no_avx2/_few_processors/_little_ram/_low_free_ram`, `translation_unavailable` (`{reason}`), `translation_too_slow_reason`, `translation_calibration_slow` (`{secs}`, `{limit}`, `{size}`), `translation_delete_model`, `translation_keep_model`, `translation_confirm_delete_old` (`{size}`), `translation_component_model_light/_accurate`, `speech_accurate_needs_gpu`.

- [x] Lettura dell'hardware in `windows/src/speech/gpu.rs`, con test sulle parti pure
  - Tipi (`Debug, Clone, PartialEq`): `GpuInfo { kind: Gpu, name: String, vram: u64, index: u32 }` (`index` = posizione in `vkEnumeratePhysicalDevices`), `CpuInfo { name: String, logical: u32, avx2: bool, ram_total: u64 }`, `Hardware { gpu: GpuInfo, cpu: CpuInfo }`. `Gpu` resta in `logic.rs`.
  - `pub fn hardware() -> &'static Hardware` (una volta per sessione, `OnceLock`, thread di lavoro); `pub fn detect() -> Gpu` resta e dà `hardware().gpu.kind`; `pub fn available_ram() -> u64` (riletta a ogni decisione). I dati della CPU si leggono a parte: un `vulkan-1.dll` assente dà `GpuInfo` con `Gpu::None` ma `CpuInfo` valida, quindi la traduzione sul processore resta possibile.
  - Memoria allineata: i buffer di output Vulkan sono struct `#[repr(C)]` (non `[u8; N]`, che non garantisce l'allineamento a 8 di `size: u64`); asserzioni di dimensione e offset (520, 260, 264, 16 e 20) con `const _: () = assert!(…)`. L'enumerazione ritenta su `VK_INCOMPLETE` finché non è completa, prima di pubblicare gli indici.
  - Parti pure: `struct DeviceInfo { kind: Gpu, name: String, vram: u64, index: u32 }`; `fn parse_heaps(&MemoryProperties) -> u64` (heap `DEVICE_LOCAL` più grande; 0 se `memoryHeapCount` > 16); `fn parse_name(&[u8]) -> String`; `fn pick_device(&[DeviceInfo]) -> Option<&DeviceInfo>` (dedicata con più memoria, a parità indice più basso; altrimenti integrata con più memoria; altrimenti `None`). `GIB: u64 = 1 << 30`.
  - Test: `heap_is_the_largest_device_local_one` (heap host da 16 GiB, `DEVICE_LOCAL` da 12 GiB e uno da 256 MiB di BAR → 12 GiB), `heap_ignores_host_only_heaps`, `garbled_heap_count_gives_zero`, `device_name_stops_at_the_nul`, `pick_prefers_discrete_then_memory_then_lowest_index`, `integrated_is_picked_only_without_a_discrete_card`, `software_devices_are_never_picked`, `struct_layout_matches_the_vulkan_abi` (dimensioni, allineamento, offset), `missing_vulkan_still_gives_cpu_facts`, `detecting_never_panics_and_is_stable`.
  - Revisione 1: `hybrid_laptop_keeps_the_discrete_cards_own_index` (`[integrata(0), dedicata(1)]` → `index == 1`).
- [x] Voci del catalogo Hy-MT3, tipi di scelta e `choose` (`core/src/speech/catalog.rs`, nuovo `windows/src/speech/models.rs` con `pub mod models;` in `speech/mod.rs`)
  - Catalogo, voci complete (`zip: false`, `marker: None`, `subdir: "translation"`, `kind: ComponentKind::TranslationModel`): `HY_MT3_LIGHT` (`id: "hy-mt3-1.8b-q4_k_m"`, `file_name: "Hy-MT3-1.8B-Q4_K_M.gguf"`, `url: "https://huggingface.co/tencent/Hy-MT3-1.8B-GGUF/resolve/02969629feae5b30a9c084179517a5de188f8862/Hy-MT3-1.8B-Q4_K_M.gguf"`, `size: 1_348_432_160`, `sha256: "bae6e591103654ff43ef0de7d1492f6e6df1f955505f6bb2cc52e86fc399a942"`) e `HY_MT3_ACCURATE` (`id: "hy-mt3-7b-q4_k_m"`, `file_name: "Hy-MT3-7B-Q4_K_M.gguf"`, `url: "https://huggingface.co/tencent/Hy-MT3-7B-GGUF/resolve/4447cb3fa166b0a9b7219fe942a7fa979ac46423/Hy-MT3-7B-Q4_K_M.gguf"`, `size: 5_145_531_232`, `sha256: "e08a5098918c6615e1a84fbe714637237bfdc832e17761bdde4bb65878eb17c9"`). SHA-256 da `lfs.oid` dell'API `https://huggingface.co/api/models/tencent/Hy-MT3-{1.8B,7B}-GGUF/tree/main`. `COMPONENTS: [Component; 7]`, le due voci in fondo (gli indici 1 e 2 di `WhisperModel::component` non cambiano); il Gemma resta fino al passo 7 (il test delle revisioni fissate e il conteggio si aggiornano lì).
  - Tipi: `TranslationModel { Light, Accurate }` con `pub fn component(self) -> &'static Component` e `pub fn id(self) -> &'static str`; `TranslationChoice { Auto, Light, Accurate }` (`Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize`, `rename_all = "lowercase"`, default `Auto`).
  - `models.rs`: `Placement { Gpu, Cpu }`; `Plan { model, placement }`; `CpuReason { NoAvx2, FewProcessors, LittleRam, LowFreeRam }`; `CpuState { Unfit(CpuReason), Untested, Passed, TooSlow }` con `usable()` (`Untested` o `Passed`); `Capacity { gpu: Gpu, vram: u64, cpu: CpuState }`; `Why { NeedsGpu { gib_needed: f32 }, Cpu(CpuReason), TooSlow }` (la causa vera, non un generico "nessun posto"); `choose(choice: TranslationChoice, cap: &Capacity) -> Option<Plan>`; `availability(model: TranslationModel, cap: &Capacity) -> Result<Placement, Why>`; `effective_choice(saved, cap) -> TranslationChoice`; `speech_accurate_fits(gpu: Gpu, vram: u64) -> bool`; `effective_speech_choice(choice: ModelChoice, gpu: Gpu, vram: u64) -> ModelChoice`. Costanti: `ACCURATE_MIN_VRAM = 7 * GIB + GIB / 2`, `LIGHT_MIN_VRAM = 2 * GIB`, `AUTO_ACCURATE_VRAM = 10 * GIB`, `SPEECH_ACCURATE_MIN_VRAM = 2 * GIB`. Integrata = nessuna scheda per la traduzione; per `speech_accurate_fits` basta heap ≥ 2 GiB. `availability` per Leggero senza scheda sufficiente restituisce la causa del processore (`Cpu(reason)` o `TooSlow`), per Accurato `NeedsGpu { 7.5 }`.
  - Test su ogni confine: `accurate_needs_a_discrete_card_with_7_5_gib` (−1 byte no, esatto sì, integrata 16 GiB no, mai su CPU), `light_needs_2_gib_on_a_discrete_card` (−1 byte → CPU se `usable`, altrimenti `None`; 2 GiB → GPU), `auto_takes_the_7b_only_from_10_gib` (10 GiB −1 → 1,8B; 10 → 7B; scheda "8 GB" a 7,9 GiB → 1,8B ma Accurato scelto a mano disponibile), `auto_falls_back_to_the_processor_then_to_nothing`, `unavailable_reasons_carry_the_real_cause` (AVX2, RAM, troppo lento, 7,5 GiB), `speech_accurate_is_blocked_without_a_card_or_under_2_gib`, `a_saved_choice_that_no_longer_fits_acts_as_auto`.
  - Revisione 3: `an_unavailable_saved_choice_is_not_overwritten` (`effective_choice` dà `Auto` per Accurato su 6 GiB e di nuovo `Accurato` su 12 GiB: funzione pura).
- [x] Controllo del processore: requisiti e calibrazione (parti pure in `models.rs`, tipo del risultato nel nucleo)
  - Nucleo (`catalog.rs`): `CpuCheck { cpu: String, model: String, secs: f64, limit: f64 }` (`Serialize, Deserialize, Clone, PartialEq, Debug`): il verdetto si conserva col limite usato, così un limite diverso non lo rilegge al contrario.
  - `models.rs`: `CpuFacts { logical: u32, avx2: bool, ram_total: u64, ram_available: u64 }`; `cpu_requirements(&CpuFacts) -> Result<(), CpuReason>` (ordine: AVX2, logici ≥ 4, RAM ≥ 4 GiB, disponibile ≥ 2 GiB; confini inclusi); `CpuReason::is_temporary()` (solo `LowFreeRam`); `CALIBRATION_MAX_SECS = 20.0`; `CALIBRATION_LINES: [&str; 10]`; `calibration_passes(secs: f64, limit: f64) -> bool`; `cpu_state(req: Result<(), CpuReason>, saved: Option<&CpuCheck>, cpu: &str, model_id: &str) -> CpuState` (confronta `secs` col `limit` salvato); `CalibrationOutcome { Passed(f64), TooSlow(f64), Aborted }`; `classify(elapsed: Duration, limit: f64) -> CalibrationOutcome` (pura: il tempo reale si misura altrove e si inietta qui); `pub fn to_save(o: CalibrationOutcome, cpu: &str, model: &str, limit: f64, overridden: bool) -> Option<CpuCheck>` (`None` per `Aborted` e quando il limite o l'hardware sono sostituiti in debug); `DebugOverrides { no_gpu, vram_gib, calibration_max_secs }` letto da `LANTERNA_DEBUG_NO_GPU`, `LANTERNA_DEBUG_VRAM_GIB`, `LANTERNA_DEBUG_CALIBRATION_SECS` solo con `cfg!(debug_assertions)`, con `parse(get)` per i test, `calibration_limit(&DebugOverrides) -> f64` e `apply(&DebugOverrides, &Hardware) -> Hardware`.
  - Test: un test per ogni confine dei requisiti (3 logici, 4 GiB −1, 2 GiB −1, senza AVX2), `the_first_missing_requirement_is_reported`, `calibration_passes_at_20_s_and_fails_above` (20,0 sì; 20,01, NaN, infinito no), `a_saved_result_counts_only_for_the_same_cpu_and_model`, `a_saved_verdict_is_read_with_its_own_limit`, `debug_overrides_never_persist`, `debug_overrides_are_ignored_in_release`, `the_calibration_batch_has_ten_lines`.
  - Revisione 2: `low_free_ram_is_temporary_and_never_saved`. Revisione 4: `an_interrupted_calibration_saves_nothing` (`Aborted` → `None`).
- [x] Argomenti e ambiente dei server: `windows/src/speech/logic.rs`, `procs.rs`, `worker.rs`, `translate.rs`
  - `logic::llama_args(model: &Path, port: u16, placement: Placement, threads: u32) -> Vec<OsString>`: GPU come oggi (`-ngl 99 -c 4096 --no-webui`); CPU `-ngl 0 --device none -t <threads>`. `logic::thread_count(logical: usize)` resta (si passa `usize`). `llama-server.exe --help` conferma `-dev, --device <dev1,dev2,..>` ("none = don't offload") e `--list-devices`.
  - `logic::server_env(gpu: &GpuInfo, placement: Placement) -> Vec<(OsString, Option<OsString>)>`: GPU = `GGML_VK_VISIBLE_DEVICES=<index>`; CPU = la stessa variabile con `None` (rimossa dall'ambiente del figlio). `Server::start(exe, args, envs: &[(OsString, Option<OsString>)], log)` applica `env`/`env_remove`; aggiornare `worker.rs`, `translate.rs::start_llama` (provvisoriamente GPU e modello di prima) e i due test di `procs.rs`.
  - `worker::start_server` sceglie `Placement::Cpu` se `gpu == Gpu::None`; il blocco del riconoscimento "Accurato" non si attiva qui (passo 8).
  - Test: `llama_args_for_the_gpu_keep_ngl_99`, `llama_args_for_the_processor_have_ngl_0_device_none_and_threads`, `server_env_pins_the_chosen_index`, `server_env_removes_the_variable_on_the_processor_path`, `a_started_server_sees_the_given_environment_and_not_the_parents` (in `procs.rs`, con la variabile impostata nel padre), `whisper_args_are_unchanged_for_the_gpu`.
  - Revisione 1: `hybrid_laptop_pins_the_discrete_index_and_the_cpu_path_hides_every_gpu`.
- [x] Impostazioni nel nucleo e pulizia delle chiavi salvate (solo il codice: l'avvio si collega al passo 6)
  - `Settings` e `for_language`: `translation_choice: TranslationChoice` (`#[serde(default)]`, nome nuovo: `translation_model` non si riusa), `translation_cpu_check: Option<CpuCheck>` (`skip_serializing_if = "Option::is_none"`), `credentials_cleaned: bool` (default `false`). Nessuna migrazione.
  - `windows/src/credential.rs`: `delete_legacy_credentials(prefix: &str) -> Result<usize, u32>`: cancella la voce generica esatta `<prefisso>` e, con `CredEnumerateW` filtro `<prefisso>/*`, ogni voce generica sotto di essa; libera il buffer dell'enumerazione (`CredFree`); `ERROR_NOT_FOUND` vale 0 voci; `Err` se una cancellazione fallisce. `pub fn legacy_prefix() -> String` dà `Lanterna/translation`, e solo nelle build di debug `LANTERNA_DEBUG_CREDENTIAL_PREFIX` lo sostituisce, così nessun test o prova reale tocca le credenziali vere. Un filtro `Lanterna/translation*` non si usa (prenderebbe voci non nostre).
  - Test: `new_fields_default_and_round_trip`, `an_old_file_with_the_removed_fields_still_loads` (tutti i campi online, `translate_auto`, `[window]` in fondo: altri valori conservati), `credentials_cleanup_deletes_only_the_exact_target_and_children` (prefisso `Lanterna/test-cleanup-<pid>`: voce esatta e due figlie cancellate, una voce `<prefisso>-other` e una sotto un altro prefisso restano), `credentials_cleanup_reports_a_failed_deletion` (la funzione ritorna `Err`, quindi il chiamante non marca il flag), `the_real_prefix_is_used_in_release`.
- [x] Rimozione dei servizi online e collegamento della pulizia (stesso comportamento, motore sempre locale)
  - Nucleo: eliminare `core/src/speech/service.rs` e il suo `pub mod`; `TranslationEngine` e il suo `pub use` da `speech/mod.rs`; in `core/src/speech/translate.rs` `ChatClient.api_key`, `tuned`, `chat_body_with` (il corpo locale di `chat_body` si scrive per intero, con tetto di token e temperatura 0,1) e il ramo `/openai` di `chat_url`, con i test di intestazione e corpo; da `Settings` i campi `translation_engine`, `translation_service`, `translation_address`, `translation_model`, `translation_notice` (i file vecchi li ignorano).
  - `windows/src/speech/logic.rs`: `TranslateFail` perde `KeyRefused`, `Forbidden`, `NoModel`, `Limit`, `Address`; riscrivere `translate_failure`, `describe_failure` e il test sul log (solo 307, 400, 500, timeout; righe 422-429).
  - `windows/src/speech/mod.rs`: via `TFail::Setup`, `TranslateEvent::NoticeAccepted` e `SetupDone`, `Form` da `Readiness`. `translate.rs`: via `Backend::Online`, `Config.engine/online/ask_about`, il ramo online di `run`; `Backend` = `port: Option<u16>`. `failure_text` passa da `translation_dialog.rs` a `app/translate_ui.rs`. `translate_ui.rs`/`auto_translate_ui.rs`: via `online_form`, `translation_setup/save`, `setting_up`, `auto_setup_done`, `AutoUi.online`, parametro `online` di `translate_begin`; `translation_dialog.rs` e `credential.rs` (salvo il passo 5) si eliminano.
  - Esito provvisorio senza scheda dedicata (prima c'era `EnableAction::Setup` verso `Online`): `EnableAction { Wait, Unavailable, Start }`, `Unavailable` quando l'hardware è noto e la scheda non è dedicata; il gestore in `auto_check` mostra `translation_no_gpu` (riscritta senza servizio online) e chiama `auto_disable()`; `engine_ready(gpu, missing_local)` e i loro test (`auto.rs` righe 273, 292, 508) si adattano. `TOutcome::Declined` resta per il rifiuto.
  - `download.rs`: via `WinHttpTransport::post_json`/`post_json_inner`, il ramo `HttpTransport` per POST e i test fino a riga 894; restano i download verificati (GET) e `LocalHttp` per il loopback. I test di `translate.rs` (righe 527-787: percorso intero, cache, annullamento, alimentazione dei generati) non si tolgono: usano il finto server loopback già presente sul percorso locale.
  - Collegamento: in `main.rs`, se `!credentials_cleaned`, un thread chiama `delete_legacy_credentials(&legacy_prefix())`, registra con `log::info!` il numero e manda `CoreEvent::CredentialsCleaned`; il gestore imposta il flag e salva solo se tutto è riuscito (in errore si riprova all'avvio dopo).
  - Testi (dieci lingue insieme, anche i segnaposto e i `?`): togliere `translation_notice_online`, `translation_error_setup`, `translation_continue` (con `Buttons::Continue` in `dialogs.rs` e `label_keys` di `confirm.rs`), `translation_dialog_title`, `translation_service_*`, `translation_address_label`, `translation_model_label`, `translation_key_label`, `translation_test*`, `translation_save`, `translation_reason_key/_forbidden/_model/_limit/_address`, `translation_engine_*`, `setting_translation_engine(_hint)`, `setting_translation_service`, `translation_key_elsewhere`, `translation_error_http_key` e quelle che il compilatore mostra inutilizzate; riscrivere `translation_no_gpu` e `setting_translate_auto_hint` ("Tutto resta su questo PC"). `translation_confirm_download` e `{terms}` restano fino al passo 7 (il Gemma è ancora scaricabile).
  - Impostazioni: via `RowId::TranslationEngine = 17` e `TranslationService = 18` (ids non riusati), `TRANSLATION_ENGINES`, il ramo di `settings_outcome`; aggiornare l'elenco di `rows_for` e il test `i == row_index(TranslationService) + 1` (la riga `TranslateAuto` segue ora `SpeechModel`).
  - Test: `cargo test --workspace` e `cargo clippy --all-targets`; ricerca senza risultati di `openai`, `anthropic`, `api_key`, `translation_dialog`, `TranslationEngine` fuori da `docs/`; `an_old_file_with_the_removed_fields_still_loads` ancora verde.
- [x] Flusso: piano, hardware, cache prima dei requisiti, calibrazione, eliminazione del Gemma (`windows/src/speech/{auto,translate,logic}.rs`, `app/{auto_translate_ui,translate_ui}.rs`, `confirm.rs`, `dialogs.rs`, `download`/`install`)
  - Hardware: `TranslateEvent::Gpu(Gpu)` → `TranslateEvent::Hardware(Arc<Hardware>)`; `App::hardware_probe()` avvia un'unica lettura in background (con `models::apply(&DebugOverrides::from_env(), …)`), richiamata da `auto_check`, da `translate_launch` e (passo 8) dall'apertura delle impostazioni. Una richiesta manuale che arriva con l'hardware ignoto si accoda (`translate.pending`) e si rivaluta all'arrivo del risultato; le offerte automatiche aspettano. Mai "ignoto = non disponibile".
  - Prontezza: `Readiness { request: u64, model: TranslationModel, missing: bool }` (il controllo copre modello e `llama-server`), legato alla generazione e al modello del piano; si invalida al cambio del piano effettivo, ai download e alle eliminazioni; i risultati vecchi si ignorano. `auto::engine_ready(plan: Option<Plan>, missing: bool, cpu: CpuState) -> bool`: vera con un piano, modello installato e, su CPU, `Passed`. `auto::enable_action(hardware_known: bool, plan: Option<Plan>) -> EnableAction`; `Unavailable` mostra `translation_unavailable` con la causa vera e chiama `auto_disable()`. `Inputs.unavailable: bool`: `decide` non dà `Ask` né `Start`.
  - Cache prima dei requisiti: `run` risolve prima la cache sorgente/destinazione (`check_cache`); un risultato completo si serve anche con il modello assente o il PC non idoneo (solo il lavoro nuovo richiede piano, modello e calibrazione). Alla scrittura di righe nuove `cache.set_info(Some(&cfg.target), model.id())`; la chiave di cache non contiene il modello. `Config`: `choice`, `hardware: Arc<Hardware>`, `cpu_check: Option<CpuCheck>`, `force_calibration: bool`; il client usa l'id del modello al posto di `"gemma"`.
  - Download: `missing_translation_components(root, model)` (modello più `llama-server`); `confirm_text` nomina il modello e aggiunge `translation_confirm_delete_old` solo se il Gemma c'è; `translation_confirm_download` riscritta senza Google né `{terms}`; `GEMMA_TRANSLATION`, `GEMMA_TERMS_URL` e il test delle revisioni fissate escono dal catalogo (`COMPONENTS` torna a 6; costante `LEGACY_TRANSLATION_FILES`).
  - Calibrazione: un solo `llama-server` sul processore (`start_llama` con `Placement::Cpu`), si cronometra la vera richiesta da 10 righe con il prompt vero, `models::classify` decide; se passa lo stesso server serve la traduzione. `Aborted` (annullamento, avvio fallito, risposta non valida) non è `TooSlow` e non salva. `TOutcome::TooSlow`: chiede con `Buttons::DeleteKeep` (`translation_delete_model` predefinito, `translation_keep_model`); per cancellare si ferma il server e se ne attende la fine, poi si toglie il file (non il motore). `TranslateEvent::Calibrated { session, check: Option<CpuCheck> }` vale solo per la sessione attiva e salva con `to_save`; il `match` esaustivo di `Finished` in `translate_ui.rs` copre `TooSlow`; `enable_result`: `TooSlow` → `Disable`.
  - Gemma: `logic::legacy_translation_files(root) -> Vec<PathBuf>` e `cleanup_legacy(root, verified: bool) -> u64`: si elimina solo dopo una verifica SHA-256 riuscita del nuovo modello (risultato del download verificato, oppure verifica del file già presente sul worker), mai con il solo controllo di dimensione; un file bloccato non è un errore; dopo l'eliminazione si aggiorna `speech_space()`.
  - Test: `engine_ready_needs_plan_installed_model_and_passed_calibration`, `readiness_of_another_model_is_ignored`, `enable_action_waits_for_hardware_and_stops_when_nothing_fits`, `decide_never_asks_when_unavailable`, `a_pending_manual_request_is_reevaluated_when_the_hardware_arrives`, `a_complete_cache_hit_is_served_without_the_model` (modello assente e PC non idoneo), `new_cues_record_the_model_id_in_the_sidecar`, `the_confirmation_names_the_old_model_only_when_it_exists`, `enable_result_turns_the_option_off_when_too_slow`, `calibrated_from_an_old_session_is_ignored`, `a_two_button_dialog_has_the_delete_button_as_default` (layout di `confirm.rs`), `calibration_reuses_the_server_on_success`, `the_model_is_deleted_only_after_the_server_has_stopped`.
  - Revisione 5: `legacy_model_is_deleted_only_after_the_new_one_is_verified` (nuovo modello della dimensione giusta ma con SHA-256 diverso → il Gemma resta; download annullato → resta; verifica riuscita → sparisce e ritorna la sua dimensione; file bloccato non fa fallire).
- [x] Righe delle impostazioni, UIA, blocco del riconoscimento (`windows/src/ui/settings_panel.rs`, `windows/src/uia.rs`, `app/uia_bridge.rs`, `app/settings_ui.rs`, `app/speech_ui.rs`)
  - Segmenti: `Control::Segmented { options, selected, disabled: Vec<bool> }` con accessore sicuro `is_disabled(j)` (vuoto = nessuno; mai `disabled[j]` diretto); un segmento disattivato non cambia selezione né fuoco né azione (clic, frecce, `Activate`, UIA), testo attenuato, e non è mai `selected`.
  - Righe: `Row.detail: Option<String>` con `Row::hint_text() -> Option<&str>` (dettaglio, altrimenti `hint`) usato per misura, disegno a capo (altezza non più fissa a 18 px, anche con più motivi sulla stessa riga) e aiuto UIA; `Control::Info { value: String }` senza parti cliccabili e saltata da `stops()`. `RowId`: `TranslationModel = 21`, `GraphicsCard = 22`, `ProcessorCheck = 23` (17 e 18 non riusati). Ordine: `SpeechModel`, `GraphicsCard`, `TranslationModel`, `ProcessorCheck` (se l'idoneità della CPU lo prevede), `TranslateAuto`, `SpeechSpace`.
  - `rows_with(s, auto_update, speech_bytes, update_check, models: &ModelsView)` con `ModelsView { hardware: Option<Arc<Hardware>>, cpu: CpuState, cpu_secs: Option<f64>, cpu_eligible: bool }`; `rows_for` usa `ModelsView::unknown()` (nessun segmento disattivato, riga "Controllo del PC…"); aggiornare ogni chiamante, compreso il test a quattro argomenti. `ProcessorCheck` deriva dall'idoneità (requisiti), non dal piano eseguibile: dopo un `TooSlow` resta visibile con il risultato e "Ripeti", anche senza film aperto e con la traduzione automatica spenta. "Ripeti" avvia `translate_begin` con `force_calibration` (non passa da `auto_start`, che richiede `enabling`) e sostituisce il risultato salvato solo a misura completata.
  - Motivi reali nelle voci disattivate ("richiede una scheda grafica con 7,5 GB", "il processore non ha AVX2", "troppo lento"); nota di rallentamento per Accurato sotto 10 GiB. `apply_change` gestisce `TranslationModel` (ignora `GraphicsCard`/`ProcessorCheck`). `open_settings` avvia `hardware_probe()`; gli eventi `Hardware` e `Calibrated` ricostruiscono il pannello aperto (`commit_settings(false)` da solo non basta) e il fuoco si riposiziona per `RowId` o su una fermata valida. Il blocco `speech_accurate_fits` si attiva qui: `worker::run` chiama `models::effective_speech_choice` prima di `pick_model`.
  - UIA: gli elementi delle impostazioni si identificano per `RowId` e numero di segmento (`ElemId::SettingRow(RowId)`, `ElemId::SettingSegment(RowId, u8)`, con identificatore di runtime derivato da questi), risolti sull'indice corrente al momento dell'uso; un elemento di una riga sparita risulta non disponibile e non un'altra riga. `settings_info` marca non focalizzabili segmenti disattivati e righe `Info`; `settings_click` non riporta successo per `Outcome::None`; abilitazione = `!is_disabled(j)`.
  - Test: `a_disabled_segment_ignores_click_keys_and_activation`, `disabled_accessor_is_bounds_safe`, `focus_skips_the_info_row`, `rows_follow_the_hardware` (12/8/6 GiB, senza scheda con CPU ok, CPU non idonea), `processor_check_row_survives_a_failed_calibration_and_needs_no_film`, `row_order_in_the_subtitles_section`, `removed_row_ids_are_not_reused`, `long_localized_hints_wrap_and_show_every_reason` (de e ja con più motivi), `uia_providers_survive_a_row_rebuild` (inserire/togliere `ProcessorCheck` non sposta le identità), `a_disabled_segment_is_reported_not_enabled_nor_focusable`, `a_saved_choice_that_no_longer_fits_shows_auto`, `focus_is_restored_by_row_id_after_a_rebuild`.
- [x] Testi nelle dieci lingue (it e en a mano, le altre otto con Codex/Gemini, poi `cargo build` che controlla chiavi, segnaposto e `?`)
  - `it.toml` riferimento: testi veri di tutte le chiavi nuove, di `translation_confirm_download`, `translation_component_model_*`, `setting_speech_model_hint`; le otto lingue partono dall'inglese provvisorio, si traducono conservando segnaposto (`{name}`, `{size}`, `{secs}`, `{limit}`, `{result}`, `{reason}`) e senza tradurre "Hy-MT3". Verifica: nessuna chiave nuova uguale all'inglese nelle otto lingue (salvo testi identici per natura); cattura delle impostazioni in tedesco e giapponese con i suggerimenti lunghi.
- [x] Documentazione: `docs/windows-app-spec.md`, `docs/verifiche-utente.md`, `installer/THIRD-PARTY-NOTICES.txt`
  - Spec: via "Online translation uses service credit"; nuova sezione "Translation models" (hardware, Automatico/Leggero/Accurato e soglie, voci disattivate con motivo, controllo del processore e calibrazione di 20 s, cache prima dei requisiti, solo indirizzi 127.0.0.1). `docs/core-spec.md` non descrive la traduzione: nessuna modifica.
  - `verifiche-utente.md`: via la riga "Se hai una chiave di un servizio online"; nuova sezione "Modelli di traduzione (3.V)" con le prove che solo l'utente può fare (scheda da 8 GB, scheda integrata o assente su un altro PC, portatile ibrido con confronto tra la scheda scelta e quella riportata da ciascun server, messaggio del requisito mancante).
  - `THIRD-PARTY-NOTICES.txt`: via la voce "Gemma 3 4B" (righe 103-109); aggiunte "Hy-MT3 1.8B" e "Hy-MT3 7B" (Apache-2.0, "no additional restrictions", `Tencent-Hunyuan/Hy-MT3/LICENSE.txt`, `https://huggingface.co/tencent/Hy-MT3-1.8B-GGUF` e `…-7B-GGUF`, scaricati sul PC dell'utente, non ridistribuiti). Le note di rilascio passate non si toccano.
- Prove reali (passo 11): sul PC dell'utente (Ryzen 5 3600, 12 logici; RX 6700 XT da 12 GiB), da fuori dal contenitore di Claude con profilo `--profile-dir` e aggiornamenti automatici spenti (memorie `msix-container-real-tests`, `test-profile-auto-update`); film in `target/real-tests/films` (21, 300, 1917); modelli di `C:\WebDev\lanterna-models\candidates` copiati nella cartella `translation\` del profilo (o `--models-dir`). Le variabili `LANTERNA_DEBUG_*` esistono solo nelle build di debug; le credenziali di prova usano `LANTERNA_DEBUG_CREDENTIAL_PREFIX`, mai quelle vere.
- [x] Prova reale: percorso GPU con Leggero (1,8B scelto a mano). Il log mostra `GGML_VK_VISIBLE_DEVICES=0`, tutti i livelli sulla GPU, il nome del dispositivo di `llama-server` uguale a `GpuInfo.name`; primi 30 minuti di 21 tradotti, circa 1,75 s per 10 righe
- [x] Prova reale: percorso GPU con Accurato (7B). Con Automatico (12 GiB ≥ 10) sceglie il 7B; circa 3,5 s per 10 righe; generati e poi tradotti insieme senza scendere sotto il tempo reale del riconoscimento
- [x] Prova reale: percorso processore forzato (`LANTERNA_DEBUG_NO_GPU=1`). Il log mostra `-ngl 0 --device none -t 6` e nessuna variabile di dispositivo anche con la variabile impostata nel padre; i requisiti passano, la calibrazione con 1,8B misura circa 11 s e passa e non si ripete alla riapertura; "Ripeti" la rifà
- [x] Prova reale: calibrazione che fallisce (`LANTERNA_DEBUG_CALIBRATION_SECS=5`). Dialogo "Elimina il modello" / "Tieni" con "Elimina" predefinito; il risultato non si salva (debug); la riga del controllo del processore resta visibile con "Ripeti"; con "Elimina" il file sparisce solo dopo l'arresto del server e il motore resta
- [x] Prova reale: soglie simulate (`LANTERNA_DEBUG_VRAM_GIB=8`, `6`, `1`). Con 8 Automatico sceglie 1,8B e Accurato è selezionabile con la nota; con 6 Accurato è disattivato con il motivo; con 1 Leggero passa al processore; le voci disattivate non rispondono né non sono focalizzabili per UIA (cattura e client UIA, senza input globale)
- [x] Prova reale: pulizia delle credenziali e Gemma. Con `LANTERNA_DEBUG_CREDENTIAL_PREFIX` di prova, voci create sotto il prefisso (e una fuori): al primo avvio sono tolte solo quelle, il log dà il conteggio, il flag si salva solo a cancellazione riuscita; il Gemma sparisce solo dopo il download verificato del nuovo modello e la conferma lo diceva
- [x] Prova reale: nessun testo fuori dal PC. Modelli già installati, sorgente e destinazione non in cache; si osservano le connessioni sia di Lanterna sia di `llama-server` (`netstat` o Resource Monitor): solo 127.0.0.1 durante una traduzione nuova; con la rete esterna disattivata le righe nuove si traducono comunque
- [x] Annotare i tempi veri e le note delle prove qui sotto, come in 3.U, e spuntare le voci di `docs/verifiche-utente.md` che fa l'utente

- Punti da controllare in revisione (cinque modi di fallire non coperti dai test nominati dei passi, ciascuno con il test aggiunto al passo che lo possiede)
  - 1. Portatile ibrido: indice Vulkan della scheda scelta e processore che nasconde ogni GPU (anche con la variabile ereditata). Test: passo 1 `hybrid_laptop_keeps_the_discrete_cards_own_index`, passo 4 `hybrid_laptop_pins_the_discrete_index_and_the_cpu_path_hides_every_gpu`.
  - 2. RAM libera bassa in quel momento: non marca il PC come non adatto per sempre e non si salva (la RAM libera si rilegge a ogni decisione, scostamento voluto dal design "una volta per sessione"). Test: passo 3 `low_free_ram_is_temporary_and_never_saved`.
  - 3. Scelta salvata che non entra più: agisce da Automatico senza riscrivere il file; la riga mostra "Automatico". Test: passo 2 `an_unavailable_saved_choice_is_not_overwritten`, passo 8 `a_saved_choice_that_no_longer_fits_shows_auto`.
  - 4. Calibrazione interrotta o fallita per altro motivo: non è `TooSlow`, non si salva e non propone di eliminare il modello. Test: passo 3 `an_interrupted_calibration_saves_nothing`.
  - 5. Eliminazione del Gemma: solo dopo verifica SHA-256 del nuovo modello, mai con la sola dimensione. Test: passo 7 `legacy_model_is_deleted_only_after_the_new_one_is_verified`.

- Note delle prove reali (2026-12-18, RX 6700 XT 12 GB, Ryzen 5 3600, film tagliati a 30 minuti, profili di prova, modelli collegati con hard link):
  - Leggero sulla scheda: prima riga italiana 15,7 s dopo la scelta della traccia (verifica del modello ~2,7 s e avvio del server 5,4 s compresi); 1,6 s ogni 10 righe; 1,6 GB di memoria video.
  - Automatico su 12 GB sceglie il 7B: 3,8 s ogni 10 righe; 5,4 GB di memoria video. Generazione e traduzione insieme: 6,5 GB in tutto, entrambe circa il 50% più lente.
  - Processore forzato: prova del processore 15,8-16,1 s (limite 20 s; nella prova comparativa a PC scarico erano ~11 s), poi 7-20 s ogni 10 righe. Il risultato si salva e alla riapertura non si ripete.
  - Prova fallita (limite forzato a 5 s): dialogo con "Elimina il modello" predefinito; con "Tieni" il modello resta, l'opzione automatica si spegne e nessun risultato viene salvato, sia rispondendo "Sì" sia con l'opzione già accesa.
  - Schede simulate 8 / 6 / 1 GB: voci in grigio con il motivo giusto, segnalate come non attive a UI Automation; con 8 GB Automatico usa il Leggero e Accurato resta sceglibile con l'avviso.
  - Pulizia delle chiavi con il prefisso di prova: cancellate solo la voce esatta e le figlie, la sorella `Lanterna/test-3vX` è rimasta; senza prefisso la build di sviluppo non pulisce nulla. Gemma cancellato dalla cartella di prova, originale intatto.
  - Connessioni durante una traduzione nuova: solo 127.0.0.1.
  - Corretto dopo le prove: con l'opzione accesa e il processore mai provato la traduzione non partiva; gli interruttori di prova bloccavano anche il salvataggio di misure vere; l'opzione restava accesa dopo una prova fallita con un interruttore attivo.
  - Non verificabile qui: il valore di `GGML_VK_VISIBLE_DEVICES` nell'ambiente del server (non registrato nel log) e un portatile con due schede.
  - Fuori da questo lavoro: la riga "Spazio usato dai modelli vocali" conta anche i modelli di traduzione; su 1917 con l'audio cambiato in inglese la traccia generata restava "Italiano" finché non si sceglieva a mano la lingua parlata.

### Funzioni dal secondo confronto con VLC e gli altri lettori (3.V–3.Z)

- Richiesta del 2026-12-18, dopo il confronto aggiornato (`docs/confronto-vlc.md`): le lacune rimaste rispetto a VLC che contano (sottotitoli da internet, apri un indirizzo, passthrough) e le idee consigliate dagli altri lettori (salta l'intro, prossimo episodio, riconoscimento degli episodi, timer di spegnimento, due sottotitoli, statistiche, velocità ricordata), più tre scelte dell'utente: sincronizzazione automatica dei sottotitoli e immagine più nitida, entrambe con uno studio prima, e telecomando dal telefono.
- Valgono le regole dell'interfaccia della 3.O: nessun pulsante nuovo nella barra (tranne quelli che compaiono solo quando servono, come "Salta intro"), primo livello del menu che non cresce, al massimo 8 voci per sottomenu oltre alle tracce, stato visibile e annullabile con un'azione, impostazioni solo per le scelte che valgono per tutti i file, prova d'uso con catture a 1366×768 e al 200% alla fine di ogni sezione.
- Dove vanno le voci nuove:
  - Riproduzione: Timer di spegnimento ▸ e Telecomando dal telefono… (da 5 a 7 voci).
  - Sottotitoli: oggi è già vicino al limite. Dimensione, Sfondo scuro e Mantieni lo stile passano in un sottomenu Aspetto ▸; così entrano Cerca online…, Secondo sottotitolo ▸ e Sincronizza con l'audio.
  - Video: Immagine più nitida ▸ e Statistiche.
  - Apri: "Apri recenti ▸" diventa "Apri ▸" con Indirizzo… in cima e poi i recenti; "Apri file…" resta al primo livello.
  - Audio: niente di nuovo nel menu; il passthrough sta nelle impostazioni.
- Tasti: Ctrl+L apri indirizzo e Ctrl+V incolla un indirizzo nella finestra; Ctrl+I statistiche. Il tasto di "Salta intro" si sceglie tra quelli liberi (C, E, T, U, V, X, Y) nella prova d'uso. Tutti nella tabella di `input.rs`, quindi anche nel riquadro F1.
- Ogni sezione finisce con testi nelle dieci lingue (Codex), `docs/windows-app-spec.md` aggiornato, le prove che richiedono l'utente in `docs/verifiche-utente.md`, sito e note di rilascio.

### 3.V Serie: episodi, salta l'intro, prossimo episodio, timer

- Riconoscimento degli episodi nel nucleo: stagione ed episodio letti dai nomi (`S01E02`, `s1e2`, `1x02`, "Episodio 2", "Ep. 2", anche con il titolo della serie davanti), con test su nomi veri e casi ambigui (anni come 1080 o 2024, risoluzioni, `x264`). Serve all'ordine della cartella quando l'ordine naturale sbaglia, alle etichette del pannello playlist ("S01E04 · titolo") e al prossimo episodio.
- Salta l'intro, il riassunto e i titoli di coda, prima fase: dai capitoli. Titoli riconosciuti in più lingue (intro, opening, OP, sigla, recap, previously, riassunto, "nelle puntate precedenti", credits, ending, ED, outro, titoli di coda); elenco nel nucleo con test. Dentro uno di questi capitoli compare un pulsante "Salta intro" / "Salta riassunto" / "Salta i titoli" in basso a destra, sopra la barra, anche a comandi nascosti, per tutta la durata del capitolo. Impostazione "Salta intro e titoli": Chiedi (predefinito, il pulsante) · Automatico (salta dopo 3 s con un messaggio e Annulla) · Mai.
- Seconda fase, per i file senza capitoli: "Segna l'intro" (menu Riproduzione o tasto) su un episodio; Lanterna ricorda l'impronta dell'audio di quel tratto e lo cerca nei primi minuti degli altri episodi della cartella, come Intro Skipper di Jellyfin. Si fa solo dopo una prova che misura affidabilità e tempo, con l'audio estratto da libmpv o dall'`ffmpeg.exe` incluso e senza librerie nuove pesanti.
- Prossimo episodio: all'inizio del capitolo dei titoli di coda, o negli ultimi 15 s se non ci sono capitoli, una scheda con miniatura, "Prossimo: S01E05" e un conto alla rovescia di 10 s, con Riproduci ora e Annulla; Annulla lascia finire il file e poi si ferma. Solo se il file successivo della playlist è un episodio successivo della stessa serie; per gli altri file la playlist va avanti come oggi. Impostazione "Prossimo episodio automatico" (accesa).
- Timer di spegnimento (Riproduzione ▸ Timer di spegnimento ▸): Spento · 15 · 30 · 60 · 90 min · Alla fine di questo file · Alla fine della playlist; poi, scelta ricordata: Metti in pausa · Chiudi Lanterna · Sospendi il PC · Spegni il PC. Il volume scende negli ultimi 10 s. Per sospendere o spegnere, un conto alla rovescia di 30 s a schermo intero con Annulla. Il timer attivo si vede nel menu con i minuti rimasti e con un messaggio a ogni cambio; il prossimo episodio automatico rispetta il timer.

- [ ] Nucleo: riconoscimento degli episodi con test; uso nell'ordine della cartella e nelle etichette della playlist
- [ ] Nucleo: titoli dei capitoli da saltare in più lingue, con test; impostazioni "Salta intro e titoli" e "Prossimo episodio automatico"
- [ ] Windows: pulsante "Salta …" con le tre modalità, tasto, accessibilità
- [ ] Windows: scheda del prossimo episodio con conto alla rovescia
- [ ] Windows: timer di spegnimento con le quattro azioni, discesa del volume e conto alla rovescia annullabile per sospensione e spegnimento
- [ ] Prova preliminare per "Segna l'intro": impronta dell'audio su una stagione vera (intro in posizioni diverse, episodi con e senza riassunto); affidabilità e tempo misurati. Decisioni annotate qui; se il risultato non è buono, questa parte si ferma
- [ ] Windows: "Segna l'intro" e ricerca negli altri episodi della cartella (solo se la prova è riuscita)
- [ ] Testi nelle dieci lingue, documentazione, verifiche dell'utente
- [ ] Verifica: test e clippy; prova reale con una serie con capitoli e una senza; timer con pausa e chiusura (sospensione e spegnimento solo fino al conto alla rovescia, poi Annulla); prova d'uso della 3.O; avvio invariato
- [ ] Sito e note di rilascio aggiornati

### 3.W Sottotitoli: da internet, due insieme, sincronizzazione automatica

- Sottotitoli da internet con OpenSubtitles (API REST di opensubtitles.com). Ricerca per impronta del file (`moviehash`) e per nome, nelle lingue preferite; i risultati con l'impronta uguale vanno in cima perché sono già a tempo. Per scaricare serve un account dell'utente (gratuito, con un limite giornaliero): nome e password vanno in Gestione credenziali di Windows (`credential.rs`), mai nel file delle impostazioni. La chiave dell'app va richiesta a OpenSubtitles: verificare le condizioni per un'app open source, che non può tenerla segreta.
- Uso: Sottotitoli ▸ Cerca online… apre un pannello con lingua, risultati (nome, lingua, a tempo o no, scaricamenti) e Scarica. Il file scaricato va accanto al video se la cartella è scrivibile, altrimenti nella cache di Lanterna, e diventa la traccia scelta. Se non c'è niente, il pannello propone "Genera con l'IA" (3.R). Ricerca automatica quando manca un sottotitolo nella lingua preferita: opzione spenta di base, perché manda a OpenSubtitles impronta e nome del file.
- Due sottotitoli insieme: Sottotitoli ▸ Secondo sottotitolo ▸ (Nessuno e le tracce, comprese quelle generate e tradotte), con `secondary-sid`. Il secondo sta sopra il primo, più piccolo, e segue lo spostamento sopra la barra; ha il suo ritardo e si ricorda per file. Con una traduzione attiva, una voce "Mostra anche l'originale" mette l'originale come secondo sottotitolo: utile a chi studia le lingue.
- Sincronizzazione automatica con l'audio, con uno studio prima. Deve correggere un ritardo fisso, una deriva (sottotitoli per 25 fps su un video a 23,976) e i tagli (versioni con pubblicità o scene diverse). Strade da confrontare:
  - alass come libreria Rust (`alass-core`, GPL-3.0 come Lanterna), con il riconoscimento della voce che usa già;
  - allineamento ai tratti di parlato che Lanterna sa già trovare (VAD di whisper.cpp) o al testo riconosciuto da whisper, senza dipendenze nuove;
  - ffsubsync scartato in partenza: è Python.
- Se lo studio va bene: Sottotitoli ▸ Sincronizza con l'audio, con avanzamento e Annulla; il file originale non si tocca, la versione sincronizzata va in cache e si ricorda per file; un messaggio dice di quanto è stato spostato, con "Annulla la sincronizzazione".

- [ ] Riordino del sottomenu Sottotitoli con Aspetto ▸, con test di `menu::build`
- [ ] Nucleo: client OpenSubtitles (ricerca, accesso, scaricamento, limiti e errori), impronta del file, con test su risposte registrate
- [ ] Windows: pannello Cerca online, account nelle impostazioni con Gestione credenziali, ricerca automatica facoltativa, ripiego su "Genera con l'IA"
- [ ] Nucleo e Windows: secondo sottotitolo con ritardo, posizione, memoria per file e "Mostra anche l'originale"
- [ ] Studio della sincronizzazione automatica: alass e allineamento al parlato su campioni con ritardo fisso, deriva 25/23,976 e tagli, più due film veri; precisione, tempo, memoria e peso misurati. Decisioni annotate qui; senza un risultato buono la sincronizzazione si ferma qui
- [ ] Windows: Sincronizza con l'audio, con cache, memoria per file e annullamento (solo se lo studio è riuscito)
- [ ] Testi nelle dieci lingue, documentazione, verifiche dell'utente (accesso a OpenSubtitles con il suo account)
- [ ] Verifica: test e clippy; prova reale di ricerca e scaricamento, due sottotitoli con un file tradotto, sincronizzazione sui campioni dello studio; prova d'uso della 3.O
- [ ] Sito e note di rilascio aggiornati

### 3.X Indirizzi, passthrough, statistiche e velocità

- Apri un indirizzo: Apri ▸ Indirizzo… (Ctrl+L) con una casella; Ctrl+V nella finestra o nella schermata vuota apre subito un indirizzo copiato. Solo `http` e `https` (anche HLS e DASH); gli altri schemi si rifiutano. YouTube e yt-dlp restano esclusi. Gli indirizzi entrano nei recenti e nella ripresa (chiave = indirizzo); niente anteprime sulla barra per i flussi in diretta e per quelli senza durata. Errori di rete con un messaggio chiaro, non una finestra vuota.
- Passthrough: impostazione "Audio all'amplificatore (passthrough)" spenta di base, con `audio-spdif` per AC3, E-AC3, DTS, DTS-HD e TrueHD. Ha senso solo con un'uscita HDMI o S/PDIF verso un amplificatore: il volume di Lanterna in quel caso non agisce, e il menu lo dice. Per la prova serve l'impianto dell'utente.
- Statistiche tecniche (Video ▸ Statistiche, Ctrl+I): un pannello di vetro dell'app, non l'overlay di mpv (non dipende da Lua né dall'OSD di mpv), con file, contenitore, codec video e audio, risoluzione, fotogrammi al secondo, HDR e Dolby Vision, bitrate, decodifica hardware in uso, fotogrammi persi e scartati, sincronia audio-video, uscita audio. Aggiornato una volta al secondo solo mentre è aperto; un pulsante copia tutto negli appunti, per le segnalazioni.
- Velocità ricordata: prima verificare cosa fa oggi Lanterna al cambio di file e alla riapertura. Obiettivo: nella stessa playlist il file successivo tiene la velocità; ogni file ricorda la sua velocità come i ritardi; un file nuovo aperto da fuori parte a 1×.

- [ ] Verifica del comportamento attuale della velocità; decisione annotata qui
- [ ] Nucleo: ripresa e recenti con indirizzi; velocità per file; impostazione del passthrough; con test
- [ ] Windows: Apri ▸ Indirizzo…, Ctrl+L e Ctrl+V, errori di rete
- [ ] Windows: passthrough nelle impostazioni e avviso sul volume
- [ ] Windows: pannello delle statistiche con copia negli appunti
- [ ] Windows: velocità ricordata secondo la decisione
- [ ] Testi nelle dieci lingue, documentazione, verifiche dell'utente (passthrough con il suo amplificatore)
- [ ] Verifica: test e clippy; prova reale con un MP4 e una lista HLS da indirizzo, statistiche su un 4K HDR e su un file con decodifica software; prova d'uso della 3.O; avvio invariato
- [ ] Sito e note di rilascio aggiornati

### 3.Y Telecomando dal telefono

- Uso: Riproduzione ▸ Telecomando dal telefono… apre un pannello con un codice QR e l'indirizzo; il telefono lo apre nel browser, senza app. Spento finché l'utente non lo apre; si spegne chiudendo Lanterna o dal pannello, che mostra i telefoni collegati.
- Riusa il server HTTP e la regola del firewall del cast (3.L), con la stessa richiesta prima di aprire la porta e l'avviso sulle reti pubbliche. Solo rete locale; ogni sessione ha un codice casuale nell'indirizzo (nel QR), senza il quale il server non risponde; nuovo codice a ogni apertura.
- Pagina piccola incorporata nell'eseguibile (HTML, CSS e JavaScript, nessuna libreria esterna), con la grafica dell'app e le lingue dell'app: titolo e miniatura, play/pausa, −10/+10 s, barra di avanzamento, volume, file precedente e successivo, tracce audio e sottotitoli, velocità, schermo intero, "Salta intro" quando compare. Stato aggiornato dal PC in tempo reale (eventi dal server), comandi che rispondono in meno di 200 ms in rete locale.
- Codice QR generato in Rust con un crate piccolo e con licenza compatibile; peso misurato.

- [ ] Nucleo: comandi e stato del telecomando sopra il server HTTP esistente, codice di sessione, con test
- [ ] Pagina del telecomando incorporata, con le lingue dell'app; prova su un telefono Android e su un iPhone (verifiche dell'utente)
- [ ] Windows: pannello con QR, telefoni collegati, firewall e spegnimento
- [ ] Testi nelle dieci lingue, documentazione
- [ ] Verifica: test e clippy; prova reale dal telefono dell'utente; codice sbagliato rifiutato; nessuna porta aperta con il telecomando spento; prova d'uso della 3.O
- [ ] Sito e note di rilascio aggiornati

### 3.Z Immagine più nitida

- Obiettivo: video a bassa risoluzione (480p, 720p, 1080p) più nitidi su schermi grandi o 4K, senza artefatti e senza scatti. Si decide tutto con uno studio prima.
- Strade da confrontare:
  - gli scaler di alta qualità già in libplacebo (`ewa_lanczossharp`, profilo `high-quality` di `gpu-next`): peso nullo;
  - shader di ingrandimento caricati con `glsl-shaders`: FSRCNNX, RAVU, Anime4K (animazione), FSR 1 di AMD e NIS di NVIDIA in versione shader; licenze da verificare una per una.
- Escluso il 2026-12-18: RTX Video Super Resolution (e l'equivalente Intel), perché l'utente non ha una GPU NVIDIA per provarla.
- Misure: qualità a confronto su catture uguali, carico della GPU, consumo, fotogrammi persi sulla RX 6700 XT e su una GPU integrata; tempo di compilazione degli shader alla prima apertura e con la cache.
- PC di prova: il PC Windows dell'utente (RX 6700 XT) e il suo MacBook Pro. Sul Mac si provano gli stessi scaler e shader con mpv per macOS e le stesse opzioni di libplacebo, finché l'app macOS (Fase 4) non è pronta; serve anche come caso del portatile a batteria (consumo e spegnimento automatico). Le misure del Mac non sostituiscono quelle di una GPU integrata sotto Windows.
- Se lo studio va bene: Video ▸ Immagine più nitida ▸ con pochi profili (Spenta · Naturale · Nitida · Animazione) e il predefinito nelle impostazioni; si spegne da solo con la batteria del portatile e sulle GPU troppo deboli, con un messaggio.

- [ ] Studio: confronto delle strade su video 480p, 720p e 1080p su schermo 4K (film e animazione), con catture e misure; licenze degli shader verificate. Decisioni annotate qui; senza un risultato buono la sezione si ferma qui
- [ ] Windows: profili nel menu Video e nelle impostazioni, spegnimento automatico con batteria o GPU debole (solo se lo studio è riuscito)
- [ ] Testi nelle dieci lingue, documentazione, licenze degli shader inclusi nelle note di terze parti
- [ ] Verifica: test e clippy; prova reale dei profili con catture; carico misurato; avvio invariato; prova d'uso della 3.O
- [ ] Sito e note di rilascio aggiornati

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
- [ ] Firma Developer ID e notarizzazione (rimandata: niente account sviluppatore per ora; il DMG firmato ad hoc è fatto, passo 48)

### 4.D Novità portate da Windows (dicembre 2026)

- Richiesta del 2026-12-17: portare sul Mac le novità Windows di 3.E (audio e altri formati), 3.H (dimensione della finestra) e 3.I (lingue). Restano fuori 3.F (aggiornamenti automatici: il Mac non ha ancora una release distribuita né la firma Developer ID, vedi 4.C) e 3.J/3.K (installer e release Windows).
- Tutto ciò che è disegnato dentro la finestra usa gli stessi valori di Windows; cornice, menu, scorciatoie e dialoghi di sistema restano da Mac.
- Ordine: prima l'unione (serve il nucleo nuovo), poi dimensione della finestra e audio in parallelo, per ultime le lingue (toccano tutti i testi, anche quelli nuovi).

- [x] Unione di `initial-development` e nucleo esposto via FFI (tipo di media, artista, album, copertina, formati, `window_size`, `ui_language`, `auto_update`)
- [x] Dimensione della finestra all'apertura di un video (Metà, Originale, Doppia, Personalizzata)
- [x] Audio: finestra compatta, copertina, schermo intero audio, funzioni video disattivate, Now Playing come musica, filtri di «Apri», tipi di documento audio e nuovi formati video
- [x] Lingue dell'interfaccia: 10 lingue dagli stessi file di Windows, scelta all'avvio e cambio immediato dalle impostazioni
- [x] Voci di sistema (menu aggiunti da macOS, pannello «Apri») nella lingua scelta, dal riavvio successivo
- [x] Esc con il pannello impostazioni aperto lo chiude soltanto, anche a schermo intero (come su Windows)

### 4.E Secondo allineamento con Windows (0.4.0 → 0.7.1 e Insta360)

- Richiesta del 2026-12-18: allineare il Mac a Windows, che nel frattempo ha aggiunto molte funzioni. Confronto fatto lo stesso giorno: 143 commit di `initial-development` dopo l'ultima unione (`bcea915`, 2026-12-17).
- Da portare: trasmissione alla TV via DLNA (3.L, con lo stile dei sottotitoli ASS), posizione di ripresa salvata a fine sessione, interfaccia 3.O, funzioni di uso comune 3.P, funzioni video 3.Q, sottotitoli generati e tradotti in locale 3.R, file Insta360 3.S con i seguiti e i file DJI Osmo 360 `.osv` (la parte fatta della 3.T).
- Solo Windows, niente da portare: installer e release Windows, regola del firewall di Windows (sul Mac c'è il permesso di rete locale), registro ed Esplora risorse, SMTC (sul Mac c'è Now Playing), UI Automation (sul Mac c'è VoiceOver), percorsi GPU AMF/D3D12 per HDR e Insta360, sito. Gli aggiornamenti automatici restano rimandati alla 4.C.
- Si porteranno quando Windows li finisce: traduzione automatica dei sottotitoli (3.U, PR aperta), Google Cast (3.N), 3.V–3.Z.
- Stessa regola della 4.D: dentro la finestra gli stessi valori di Windows; cornice, menu, scorciatoie e dialoghi di sistema da Mac. I testi nuovi vengono dagli stessi file `windows-kit/i18n/*.toml`.
- Ordine: prima l'unione, poi un passo alla volta perché quasi tutti toccano menu, impostazioni e `PlayerController`; DLNA, sottotitoli generati e Insta360 si possono fare in parallelo in cartelle di lavoro separate.
- [x] Passo 35: unione di `initial-development` in `macos-development`; nucleo, FFI e app Mac compilano, test del nucleo e Swift passano
- Fatto il 2026-12-18 (passo 35): unione senza modifiche a `windows/`. Conflitti risolti in `core/src/player.rs` e `core/tests/integration.rs` (tenuti il rendering OpenGL e `set_mpv_property` del Mac insieme alle novità di Windows) e nel piano. Il ponte ora ha `ProjectionKind::DualFisheye` e lascia i campi nuovi di `Settings` (e `lenses`) ai valori predefiniti; `Info.plist` dichiara `.insv` e `.osv`; il menu usa il nuovo titolo «Audio». Un test di `core/src/insta360.rs` usava un percorso Windows e ora è portabile. Quattro test di integrazione e due del casting restano rossi sul Mac solo per campioni o `ffmpeg.exe` mancanti.
- [x] Passo 36: posizione di ripresa salvata quando la sessione finisce (uscita, spegnimento, fine sessione, `SIGTERM`/`SIGHUP`/`SIGINT`)
- [x] Passo 37: interfaccia 3.O (menu contestuale riordinato con i sottomenu come Windows, pannello dei tasti generato dalla tabella dei tasti, conferme più chiare)
- [x] Passo 38: funzioni di uso comune 3.P (ritardi di sottotitoli e audio salvati per file, dimensione e sfondo dei sottotitoli, ripetizione file e cartella, uscita audio, file recenti nella schermata vuota, più file trascinati come playlist, impostazioni in gruppi)
- [x] Passo 39: funzioni video 3.Q (riempi lo schermo, rotazione con adattamento della finestra, ripetizione A-B con il tratto sulla barra, deinterlacciamento automatico, ordine casuale, pannello playlist)
- [x] Passo 40: trasmissione alla TV via DLNA (pulsante, sottomenu, telecomando, qualità, TV ricordate, sottotitoli; `ffmpeg` con VideoToolbox; permesso di rete locale)
- [x] Passo 40b: `ffmpeg` da riga di comando dentro `Lanterna.app` (FFmpeg LGPL con codificatori aac/ac3, muxer mpegts/adts e VideoToolbox, compilato da `macos/tools/build-deps.sh`), così anche la build release converte per la TV i file che non riproduce così come sono
- [x] Passo 41: sottotitoli generati e tradotti in locale 3.R (whisper.cpp e llama.cpp con Metal, generazione avanti rispetto alla riproduzione, avanzamento, annullamento, traduzione, impostazioni)
- [x] Passo 41b: pubblicare il runtime whisper per macOS (tag `whisper-runtime-4`, lavoro `build-macos` di `whisper-runtime.yml`) e fissarne dimensione e SHA-256 in `WHISPER_RUNTIME_MACOS_ARM64` di `core/src/speech/catalog.rs`
- [x] Passo 42: file Insta360 e DJI Osmo 360 (lenti unite in vista 360, ripiego sull'anteprima LRV, avvisi con icone, miniature, playlist, livellamento dell'orizzonte, sfera di orientamento al posto della bussola)
- [x] Passo 43: verifica finale della 4.E sul Mac: build release universale, giro completo a schermo con le funzioni nuove, test, documentazione
- [x] Passo 44: lavoro Windows del 18-12 (cucitura DJI Osmo 360 e 360 II con la calibrazione della camera, raddrizzamento continuo dell'orizzonte per Insta360 X3, X4, ONE RS 1 pollice e ONE X2)
- [ ] Prova a schermo del passo 44 sul Mac con i file veri delle camere (sul PC Windows in `C:\WebDev\campioni-360`, da copiare sul Mac e indicare con `LANTERNA_CAMPIONI`): unione delle lenti DJI senza giunture visibili e orizzonte dritto mentre la camera si muove
- Verifica finale (passo 43): `cargo test -p lanterna-core` passa tranne i 3 test noti sui campioni 360 (`integration.rs`); clippy nucleo e FFI senza avvisi; test FFI (110 + 2 + 16), `test_gen_strings.py` (8) e `swift test` (101) passano; `build.sh release` universale (eseguibile e `ffmpeg` incluso `x86_64 arm64`), l'app release riproduce un campione; giro a schermo con catture della sola finestra (schermata vuota con «Continua a guardare», pannello impostazioni, scorciatoie, playlist, tratto A-B, traduzione online, campione Insta360, tedesco senza troncature), nessuna differenza da correggere
- Stringhe: tutte le chiavi sono presenti nelle 10 lingue (shared e `macos/i18n`); nessun segnaposto inglese nei file non inglesi (solo parole uguali come «Audio», «Video», «Format:»)
- Da fare dopo: nessuna TV vera provata (il pulsante di trasmissione compare solo con una TV nota); firma Developer ID ancora da fare (4.C); portare 3.U, 3.N e 3.V–3.Z quando Windows le finisce

### 4.F Terzo allineamento con Windows e release automatica per macOS

- Richiesta del 2026-12-18: portare il Mac in pari con Windows e unire `macos-development` in `initial-development`; la release che parte da sola con l'unione su `main` (oggi solo l'installer Windows) deve pubblicare anche l'app Mac.
- Da portare (45 commit di `initial-development` dopo l'ultima unione): traduzione automatica dei sottotitoli 3.U, modelli Hy-MT3 con verifiche del PC e traduzione solo locale 3.V, correzioni del nucleo per Insta360 e «riproduci di nuovo a fine file». 3.N e 3.W–3.Z non sono ancora iniziate su Windows: restano fuori.
- Release Mac senza account sviluppatore (vedi 4.C): app universale firmata ad hoc in un DMG, non notarizzata; al primo avvio va aperta da Impostazioni di Sistema > Privacy e sicurezza > «Apri comunque». La firma Developer ID si aggiunge quando c'è l'account.
- Stessa versione per Windows e Mac: il controllo della release confronta anche `macos/Info.plist` e `macos/ffi/Cargo.toml`. Una release viene pubblicata solo se entrambe le build passano.
- Ordine: prima l'unione, poi 3.U e 3.V una dopo l'altra (toccano gli stessi file); la release automatica in parallelo, in una cartella di lavoro separata.

- [x] Passo 45: unione di `initial-development` in `macos-development`; nucleo, FFI e app Mac compilano, test del nucleo, FFI e Swift passano
  - Fatto il 2026-12-18 (passo 45): unione senza conflitti di testo (nemmeno nel piano, che tiene insieme la 4.F del Mac e la 3.U/3.V di Windows) e senza modifiche a `windows/` oltre a quelle portate dall'unione. Il ponte FFI segue il nucleo nuovo: `set_info` della cache sostituito dalla logica di lingua di Windows (`set_model`, `lock_language`, `note_heard`), `GEMMA_TRANSLATION` sostituito da `HY_MT3_LIGHT`, link dei termini di Gemma tolto. Il nucleo non ha più il servizio di traduzione online: per non toccare Swift, `speech/service.rs` (copia dell'elenco servizi tolto dal nucleo) e `speech/legacy.rs` (motore, servizio, indirizzo, modello e avvisi online tenuti in memoria per la sessione, non più su disco; `KeyedTransport` aggiunge la chiave API al client del nucleo) tengono vivo il dialogo online. I testi online tolti da `windows-kit/i18n` sono stati spostati in `macos/i18n/*.toml` con prefisso `mac_` e le chiavi Swift/Rust rinominate. Per il passo 47: rimuovere tutto questo (dialogo online, righe motore/servizio delle impostazioni, `legacy.rs`, `service.rs`, `keyring.rs`, chiavi `mac_translation_*`) e portare i modelli Hy-MT3 locali; il link dei termini del modello non c'è più.
- [x] Passo 46: traduzione automatica dei sottotitoli 3.U sul Mac (domanda e avvio automatico, indicatore di traduzione, interruttore, sottotitoli nascosti solo durante la traduzione)
  - Fatto il 2026-12-18 (passo 46): portata la 3.U di Windows. Logica pura in `macos/ffi/src/speech/auto.rs` (copia di `windows/src/speech/auto.rs` di allora, con la risposta ritirata di da59944), stato per file e flusso in `macos/ffi/src/speech_ctl/auto_flow.rs`; il motore resta il ponte `legacy.rs`/`service.rs` (passo 47). Domanda con casella «Non chiedere più» (NSAlert nativo scuro, chiusa dal nucleo se non vale più), avvio automatico, sottotitoli originali nascosti solo durante l'attesa, traduzioni già salvate all'apertura, indicatore «Traduzione dei sottotitoli…» (`WorkingView`, stessi valori di Windows) e interruttore nelle impostazioni dopo il servizio. `translate_auto` e `translate_never_ask` ora passano dal ponte. Provato a schermo la domanda e l'indicatore (con un gancio di debug); una traduzione vera non provata: il Mac non ha motore né modelli installati.
- [x] Passo 47: modelli Hy-MT3 e traduzione solo locale 3.V sul Mac (scelta del modello dall'hardware, verifica del processore, servizi online rimossi con pulizia delle chiavi salvate, impostazioni)
  - Fatto il 2026-12-18 (passo 47): sul Mac la traduzione e solo locale con i modelli Hy-MT3 (Leggero e Accurato), scelti dalla memoria del Mac (soglie 2 e 7,5 GiB, Automatico da 10 GiB; Intel senza motore); rimossi servizi online, ponte temporaneo e dialogo; pulizia una tantum delle chiavi nel Portachiavi (`credentials_cleaned`); impostazioni con scheda grafica e modello di traduzione. Verifica del processore, calibrazione e blocco della GPU non portati (nessun motore CPU, solo Metal).
- [x] Passo 48: release automatica per macOS: `release.yml` costruisce, prova e impacchetta l'app universale in un DMG su un runner macOS e la allega alla stessa release dell'installer Windows
  - Fatto il 2026-12-19 (passo 48): PR #143: job `build-macos` sul runner `xcode-27`, DMG universale `Lanterna-<versione>-macOS-universal.dmg` firmato ad hoc nella stessa release dell'installer Windows, versioni Mac portate a 0.7.1 e controllate da `prepare`, `FileAssociationTests` saltato in CI perché dipende dal database dei tipi del runner, primo build a cache fredda circa 24 min.
- [x] Passo 49: verifica finale della 4.F (build release universale, giro a schermo delle funzioni nuove, test) e PR `macos-development` → `initial-development`
  - Fatto il 2026-12-19 (passo 49): controlli completi sul ramo con i passi 45-48: clippy `-D warnings` pulito su nucleo e ponte FFI; test del nucleo 400+15+17+9+12 ok e integrazione 78 ok / 3 falliti (i 3 noti sui 360 di esempio); test del ponte FFI 150 ok (il test `cast` ha fallito una volta per timeout nella corsa completa e passa 2 volte su 2 da solo); `test_gen_strings.py` 8 ok; `swift test` 229 test senza errori, `FileAssociationTests` compresi; `macos/build.sh release` ok: eseguibile e ffmpeg inclusi `x86_64 arm64`, `codesign --verify --deep --strict` ok. Giro a schermo con HOME usa e getta: l'app release si apre e riproduce un video 360 con la bussola; impostazioni e menu contestuale non provati a schermo perché l'accesso al computer non era approvabile da remoto.

## Fase 5 — Rilascio

- [x] Verificare gli obblighi di licenza di libmpv (LGPL) e FFmpeg
- Fatto il 2026-12-18: sorgenti corrispondenti pubblicati nella release di servizio `libmpv-sources-1` (i 22 archivi fissati dallo script, verificati con SHA-256, lo script e le istruzioni; 71 MB); `THIRD-PARTY-NOTICES.txt` e `licenses/README.txt` con URL del progetto e del sito, dove sono i sorgenti, offerta scritta valida 3 anni e i componenti scaricati a richiesta (motore whisper.cpp, modelli whisper, llama.cpp, Gemma con i suoi termini d'uso). Entrano nell'installer dalla prossima versione dopo la 0.7.0. Per il Mac resta da fare lo stesso con la sua build.
- Informazioni (passo 26): i crediti nel pannello «Informazioni su Lanterna» sono fatti sul Mac (elenco dei componenti dal README delle licenze, pulsanti per la cartella `Licenses` e per `THIRD-PARTY-NOTICES.txt`); resta da verificare il resto degli obblighi.
- Fatti (passo 23): la libmpv dell'app macOS è ora LGPL-2.1 o successiva nel complesso: mpv con `-Dgpl=false`, FFmpeg senza `--enable-gpl`, `--enable-version3` e `--enable-nonfree` (lo script si ferma se configure riporta un'altra licenza), libplacebo e FriBidi LGPL-2.1+, libass ISC, HarfBuzz MIT, FreeType FTL, dav1d BSD-2. Librerie dinamiche separate (sostituibili). Testi delle licenze e README con versioni e URL dei sorgenti in `Contents/Resources/Licenses`. Mancano: sorgenti (o offerta scritta) distribuiti con i binari, crediti nella finestra Informazioni, riga di credito FTL nella documentazione; la libmpv di Windows (build shinchiro) non è stata esaminata.
- Windows (fatto): libmpv LGPL compilata dai sorgenti con `windows/tools/build-libmpv.sh` (MSYS2 UCRT64, versioni fissate e verificate con SHA-256; mpv 0.42 `-Dgpl=false`, FFmpeg 9.1 LGPL, libplacebo d3d11 + libdovi, libass DirectWrite, uchardet). DLL da 51,6 MB invece di 123, avvio più rapido (1080p 191 contro 205 ms, 4K HDR 194 contro 229) e meno memoria; installer da 17,8 MB invece di 34,7, con i testi delle licenze e `THIRD-PARTY-NOTICES.txt`. Pannello "Informazioni su Lanterna" (menu contestuale) con versione, componenti e licenze lette da `licenses/README.txt`, pulsanti per aprire licenze e note. Mancano, come sul Mac: sorgenti o offerta scritta con i binari e URL pubblico del progetto nelle note.
- [ ] Prima versione pubblica Windows
- [ ] Prima versione pubblica macOS
