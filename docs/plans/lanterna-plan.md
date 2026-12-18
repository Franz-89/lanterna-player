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
- [ ] `lanterna-setup`: schermate (benvenuto con lingua e opzioni, avanzamento, fine) con la grafica dell'app, tastiera e accessibilità
- [x] `lanterna-setup`: aggiornamento sopra l'app aperta (Restart Manager), passaggio da un'installazione Inno, modalità silenziosa compatibile con i parametri di Inno
- Chiusura dell'app in aggiornamento: Restart Manager sui soli file exe/dll della cartella di installazione, `RmShutdown` senza forzare (attesa massima 15 s, poi errore chiaro e nessuna sostituzione). L'app chiusa da Restart Manager esce da `WM_CLOSE` (salva impostazioni e posizione di ripresa). `WM_QUERYENDSESSION`/`WM_ENDSESSION` non sono gestiti: allo spegnimento di Windows l'app non passa da `close_requested`.
- [ ] `lanterna-uninstall`: schermate, rimozione completa, casella per le impostazioni, autocancellazione, modalità silenziosa
- [ ] `installer/build.ps1` senza Inno, con firma di tutti gli eseguibili; dimensione dell'installer non oltre quella di oggi
- [ ] `installer/test-install.ps1` riscritto per il nuovo installer: gli stessi 53 controlli più passaggio da Inno 0.2.0, aggiornamento silenzioso avviato da una vera app 0.2.0 e mantenimento delle scelte
- [ ] Verifica: prova reale di installazione, aggiornamento e disinstallazione in italiano e in un'altra lingua, con catture; Windows 10 e lettore predefinito
- [ ] Pulizia: tolti `lanterna.iss` e `gui-lib.ps1`, README dell'installer aggiornato

### 3.K Release 0.3.0

- [ ] Versione 0.3.0, installer costruito e provato, release `v0.3.0` su GitHub; un'app 0.2.0 si aggiorna da sola alla 0.3.0
- [ ] Sito: lingue disponibili e dimensione dell'installer aggiornate, verificato online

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
- [ ] Passo 35: unione di `initial-development` in `macos-development`; nucleo, FFI e app Mac compilano, test del nucleo e Swift passano
- [ ] Passo 36: posizione di ripresa salvata quando la sessione finisce (uscita, spegnimento, fine sessione, `SIGTERM`/`SIGHUP`/`SIGINT`)
- [ ] Passo 37: interfaccia 3.O (menu contestuale riordinato con i sottomenu come Windows, pannello dei tasti generato dalla tabella dei tasti, conferme più chiare)
- [ ] Passo 38: funzioni di uso comune 3.P (ritardi di sottotitoli e audio salvati per file, dimensione e sfondo dei sottotitoli, ripetizione file e cartella, uscita audio, file recenti nella schermata vuota, più file trascinati come playlist, impostazioni in gruppi)
- [ ] Passo 39: funzioni video 3.Q (riempi lo schermo, rotazione con adattamento della finestra, ripetizione A-B con il tratto sulla barra, deinterlacciamento automatico, ordine casuale, pannello playlist)
- [ ] Passo 40: trasmissione alla TV via DLNA (pulsante, sottomenu, telecomando, qualità, TV ricordate, sottotitoli; `ffmpeg` con VideoToolbox; permesso di rete locale)
- [ ] Passo 41: sottotitoli generati e tradotti in locale 3.R (whisper.cpp e llama.cpp con Metal, generazione avanti rispetto alla riproduzione, avanzamento, annullamento, traduzione, impostazioni)
- [ ] Passo 42: file Insta360 e DJI Osmo 360 (lenti unite in vista 360, ripiego sull'anteprima LRV, avvisi con icone, miniature, playlist, livellamento dell'orizzonte, sfera di orientamento al posto della bussola)
- [ ] Passo 43: verifica finale della 4.E sul Mac: build release universale, giro completo a schermo con le funzioni nuove, test, documentazione

## Fase 5 — Rilascio

- [ ] Verificare gli obblighi di licenza di libmpv (LGPL) e FFmpeg
- Informazioni (passo 26): i crediti nel pannello «Informazioni su Lanterna» sono fatti sul Mac (elenco dei componenti dal README delle licenze, pulsanti per la cartella `Licenses` e per `THIRD-PARTY-NOTICES.txt`); resta da verificare il resto degli obblighi.
- Fatti (passo 23): la libmpv dell'app macOS è ora LGPL-2.1 o successiva nel complesso: mpv con `-Dgpl=false`, FFmpeg senza `--enable-gpl`, `--enable-version3` e `--enable-nonfree` (lo script si ferma se configure riporta un'altra licenza), libplacebo e FriBidi LGPL-2.1+, libass ISC, HarfBuzz MIT, FreeType FTL, dav1d BSD-2. Librerie dinamiche separate (sostituibili). Testi delle licenze e README con versioni e URL dei sorgenti in `Contents/Resources/Licenses`. Mancano: sorgenti (o offerta scritta) distribuiti con i binari, crediti nella finestra Informazioni, riga di credito FTL nella documentazione; la libmpv di Windows (build shinchiro) non è stata esaminata.
- Windows (fatto): libmpv LGPL compilata dai sorgenti con `windows/tools/build-libmpv.sh` (MSYS2 UCRT64, versioni fissate e verificate con SHA-256; mpv 0.42 `-Dgpl=false`, FFmpeg 9.1 LGPL, libplacebo d3d11 + libdovi, libass DirectWrite, uchardet). DLL da 51,6 MB invece di 123, avvio più rapido (1080p 191 contro 205 ms, 4K HDR 194 contro 229) e meno memoria; installer da 17,8 MB invece di 34,7, con i testi delle licenze e `THIRD-PARTY-NOTICES.txt`. Pannello "Informazioni su Lanterna" (menu contestuale) con versione, componenti e licenze lette da `licenses/README.txt`, pulsanti per aprire licenze e note. Mancano, come sul Mac: sorgenti o offerta scritta con i binari e URL pubblico del progetto nelle note.
- [ ] Prima versione pubblica Windows
- [ ] Prima versione pubblica macOS
