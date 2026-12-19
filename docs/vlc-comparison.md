# Lanterna, VLC e gli altri lettori: confronto delle funzioni

- Prima versione: 17 dicembre 2026, con Lanterna 0.2.0.
- Aggiornato il 18 dicembre 2026: Lanterna 0.7.1 (app Windows), stato verificato nel codice.
- Confronto con VLC 3.0.24, l'ultima versione stabile (22 settembre 2026). VLC 4.0 non è ancora uscito: esiste solo nelle build notturne.
- Nuovo in questa versione: funzioni interessanti di altri lettori (PotPlayer, MPC-HC e MPC-BE, mpv e mpv.net, SMPlayer, IINA, Infuse, Movist Pro, Plex, Jellyfin, Kodi, MX Player).

## In breve

- Dal 17 dicembre Lanterna ha chiuso quasi tutte le lacune di uso comune rispetto a VLC (sezioni 3.O–3.R del piano): ritardi di sottotitoli e audio ricordati per file, file recenti, dimensione e sfondo dei sottotitoli, ripetizione, A-B, casuale, pannello playlist, dispositivo audio, dialoghi più chiari, riempi lo schermo, rotazione, deinterlacciamento automatico. Ha anche le 10 lingue, la trasmissione ai televisori DLNA con l'interfaccia e i sottotitoli generati in locale.
- Ciò che VLC fa ancora in più è quasi tutto coda lunga (dischi, conversione, streaming, cattura, estensioni). Le lacune rimaste che contano: **sottotitoli scaricati da internet, apri un indirizzo, due sottotitoli insieme**, e Google Cast, già nel piano.
- Dagli altri lettori arrivano le idee più interessanti, perché VLC non le ha: **salta l'intro, prossimo episodio con conto alla rovescia, timer di spegnimento, sincronizzazione automatica dei sottotitoli con l'audio, doppi sottotitoli insieme alla traduzione, statistiche tecniche**. Quasi tutte costano poco con libmpv o riusano pezzi che Lanterna ha già (whisper, `ffmpeg.exe`, server HTTP del cast).

## Come sono state scelte le funzioni

- **Uso:** quanto è probabile che un utente qualunque la usi almeno una volta al mese. Non esistono dati pubblici sull'uso delle funzioni dei lettori: le valutazioni sono stime, basate su recensioni, forum, richieste degli utenti e su quali lettori hanno copiato la funzione.
- **Costo:** *basso* = opzione o filtro già in libmpv, o un pezzo che Lanterna ha già; *medio* = un pannello o una logica nuova; *alto* = dipendenze esterne, servizi online, modelli o account.
- **Peso:** si scarta ciò che aggiunge megabyte all'installer, impostazioni avanzate o manutenzione continua, in linea con i non-obiettivi del README.

## Confronto con VLC per categoria

Legenda: ✅ presente, 🟡 in parte o in sviluppo, ❌ assente. "Novità" indica ciò che è arrivato dopo il 17 dicembre.

| Funzione | VLC 3.0.24 | Lanterna 0.7.1 | Uso (stima) |
|---|---|---|---|
| **Riproduzione** | | | |
| Formati, decodifica hardware, HDR con tone mapping | ✅ | ✅ libplacebo | alto |
| Dolby Vision (profilo 5) | ❌ colori sbagliati | 🟡 libdovi incluso, non verificato su un file reale | basso |
| Velocità, fotogramma per fotogramma, capitoli | ✅ | ✅ | alto |
| Ripresa dal punto in cui si era rimasti | ✅ chiede "continuare?" | ✅ automatica, con ritardi e tracce del file | alto |
| Ripetizione del file o della cartella | ✅ | ✅ novità (Ctrl+R) | medio |
| Ripetizione A-B | ✅ | ✅ novità (B, tratto sulla barra) | basso |
| Riproduzione casuale | ✅ | ✅ novità | basso |
| Vai a un tempo preciso | ✅ Ctrl+T | ❌ escluso per scelta | basso |
| Segnalibri dentro il file | ✅ | ❌ | basso |
| **Playlist e raccolta** | | | |
| Più file trascinati o selezionati → playlist | ✅ | ✅ novità | medio |
| Pannello playlist | ✅ modificabile, coda | 🟡 novità: elenco e salto, senza riordino | medio |
| File recenti | ✅ | ✅ novità, con "Continua a guardare" | alto |
| Libreria multimediale | 🟡 semplice | ❌ per scelta | basso |
| **Audio** | | | |
| Tracce, scelta automatica per lingua | 🟡 lingua preferita | ✅ | alto |
| Ritardo audio | ✅ | ✅ novità, ricordato per file | medio |
| Dispositivo di uscita | ✅ | ✅ novità | medio |
| Dialoghi più chiari, compressore | 🟡 nascosto nelle impostazioni | ✅ novità (D) | medio |
| Equalizzatore, spazializzatore | ✅ | ❌ | basso |
| Passthrough (Dolby/DTS all'amplificatore) | ✅ | ❌ | basso |
| Volume oltre il 100% | ✅ fino al 200% | ✅ fino al 130% | medio |
| **Sottotitoli** | | | |
| Caricamento automatico e manuale | ✅ | ✅ | alto |
| Ritardo | ✅ | ✅ novità, ricordato per file | alto |
| Dimensione e sfondo | ✅ | ✅ novità, con "mantieni lo stile" per gli ASS | medio |
| Sopra la barra dei comandi | ❌ | ✅ | medio |
| Generati dall'audio con l'IA, in locale | ❌ solo una demo del 2025 | ✅ novità (whisper sulla GPU) | — |
| Tradotti | ❌ | ✅ novità: a mano, con un server locale o un servizio compatibile OpenAI; automatica in programma (3.U) | — |
| Scaricati da internet (OpenSubtitles) | 🟡 estensione VLSub | ❌ | medio |
| Due sottotitoli insieme | ❌ | ❌ | basso |
| **Video** | | | |
| Proporzioni, istantanea | ✅ | ✅ | medio |
| Riempi lo schermo | ✅ | ✅ novità (Z) | medio |
| Rotazione | ✅ | ✅ novità, ricordata per file | basso |
| Deinterlacciamento | ✅ | ✅ novità, automatico | basso |
| Luminosità, contrasto, effetti | ✅ | ❌ per scelta | basso |
| Video a 360° e 180° | ✅ | ✅ con inerzia e bussola | basso |
| Anteprima sulla barra di avanzamento | ❌ (arriva con 4.0) | ✅ | alto |
| **Finestra e sistema** | | | |
| Schermo intero, sempre in primo piano | ✅ | ✅ | alto |
| Picture-in-Picture | ❌ | ✅ | medio |
| Elenco dei tasti | 🟡 nelle impostazioni | ✅ novità (F1) | medio |
| Tasti personalizzabili, gesti del mouse | ✅ | ❌ per scelta | basso |
| Lingue dell'interfaccia | ✅ moltissime | ✅ novità: 10 | alto |
| Installazione senza amministratore, aggiornamenti silenziosi | ❌ | ✅ con "Controlla ora" | alto |
| **Rete e TV** | | | |
| Apri un indirizzo (http, https, HLS) | ✅ | ❌ | medio |
| YouTube e altri siti | ❌ script rimosso in 3.0.24 | ❌ | medio |
| Cartelle di rete SMB, NFS, UPnP | ✅ | 🟡 solo i percorsi `\\server\…` | basso |
| Televisori DLNA | ❌ (solo in 4.0) | ✅ novità: pulsante, elenco, conversione sulla GPU, sottotitoli | medio |
| Chromecast | ✅ | 🟡 in programma (3.N) | medio |
| **La coda lunga di VLC** | | | |
| Dischi, conversione, streaming, registrazione, cattura, estensioni, skin, interfaccia web | ✅ | ❌ per scelta | basso |

## Cosa fa ancora VLC in più

- Da considerare:
  - **Sottotitoli scaricati da internet.** Ce l'hanno quasi tutti i lettori concorrenti (SMPlayer, PotPlayer, GOM, KMPlayer, IINA, Infuse, MX Player). Si unisce bene a ciò che Lanterna ha già: prima i file accanto al video, poi la ricerca online, e solo se non c'è niente la generazione con whisper.
  - **Apri un indirizzo** (incolla un link nella finestra): libmpv lo fa già, il costo è una casella. Escluso il 17 dicembre "per ora".
  - **Due sottotitoli insieme:** VLC non li ha, ma altri sì (vedi le idee sotto).
  - **Passthrough** verso un amplificatore: pochi utenti, ma per loro è decisivo; in libmpv è un'opzione (`audio-spdif`). Una voce nelle impostazioni.
- Già nel piano: Google Cast (3.N).
- Da non fare: equalizzatore ed effetti, tasti personalizzabili, gesti del mouse, libreria, segnalibri, vai a un tempo, cartelle di rete, coda modificabile, dischi e tutta la coda lunga. Restano poco usati o contro i non-obiettivi.

## Idee dagli altri lettori

| Idea | Chi ce l'ha | Uso (stima) | Costo per Lanterna |
|---|---|---|---|
| Salta l'intro, il riassunto e i titoli di coda | Plex, Jellyfin, Infuse 8.4, Kodi, IINA (estensione), mpv (script) | alto per le serie | basso dai capitoli; alto con l'impronta audio |
| Prossimo episodio con conto alla rovescia | Netflix, YouTube, Kodi (Up Next), Plex, Jellyfin, Emby | alto per le serie | basso |
| Riconoscimento degli episodi (S01E02) nella cartella | Movist Pro, Infuse, Plex | medio | basso |
| Timer di spegnimento e azione a fine riproduzione | MPC-HC/BE, PotPlayer, SMPlayer, MX Player | medio | basso |
| Sincronizzazione automatica dei sottotitoli con l'audio | mpv (autosubsync con alass o ffsubsync) | medio | medio, ma riusa whisper |
| Due sottotitoli insieme (originale + traduzione) | Movist Pro, LLPlayer, asbplayer, mpv-android | basso, alto per chi studia lingue | basso |
| Statistiche tecniche sul video | mpv, PotPlayer, MPC | basso, utile per le segnalazioni | basso |
| Velocità ricordata | mpvKt, YouTube | medio per lezioni e podcast | basso |
| Immagine più nitida (shader di ingrandimento) | mpv/mpv.net (FSRCNNX, Anime4K), PotPlayer | medio | basso, ma carica la GPU |
| RTX Video Super Resolution | VLC, MPC con MPC Video Renderer | medio con GPU NVIDIA | da verificare in libmpv |
| Telecomando dal telefono (pagina web + codice QR) | MPC-HC/BE, Kodi, SMPlayer | medio per chi usa il PC sul televisore | medio, riusa il server HTTP del cast |
| Salva una clip o una GIF dal tratto A-B | mpv (script), PotPlayer | basso | medio, riusa `ffmpeg.exe` |
| Segnalibri con miniatura | PotPlayer, MPC | basso | medio |
| Locandine e dati del film (TMDB) | Infuse, Plex, Jellyfin, Kodi | medio | medio, manda i nomi dei file a terzi |
| Dizionario cliccando una parola del sottotitolo | IINA (estensione), Memento, Yomipv | basso | alto |
| Cambio automatico della frequenza dello schermo (24 Hz) | MPC, PotPlayer, Kodi | basso | alto |
| Trakt, estensioni JavaScript, fluidità a 60 fps (SVP) | Infuse, IINA, PotPlayer | basso | alto |

## Proposta

Scelte del 18 dicembre 2026, nel piano di lavoro (`docs/plans/lanterna-plan.md`, sezioni 3.V–3.Z): tutte le consigliate qui sotto; dalle lacune rispetto a VLC sottotitoli da internet, apri un indirizzo e passthrough; tra quelle da valutare la sincronizzazione automatica dei sottotitoli e l'immagine più nitida, entrambe con uno studio prima, e il telecomando dal telefono.

### Consigliate: molto usate o molto distintive, costo basso

- **Salta l'intro e i titoli di coda.** Un pulsante "Salta intro" sopra il video quando la riproduzione è dentro un capitolo che si chiama intro, opening, sigla, recap, riassunto, credits, ending o titoli di coda; su richiesta salto automatico dopo un breve ritardo ("chiedi" come predefinito, come consigliano gli utenti di Jellyfin). Seconda fase, per i file senza capitoli: "Segna l'intro" una volta e Lanterna la cerca negli altri episodi della cartella; il confronto dell'audio (come Intro Skipper di Jellyfin) è più costoso e va provato prima.
- **Prossimo episodio.** Negli ultimi secondi, o all'inizio del capitolo dei titoli di coda, una scheda "Prossimo: S01E04 tra 10 s" con miniatura, Annulla e Riproduci ora. Lanterna ha già la playlist della cartella: è solo interfaccia. Serve anche a evitare che finisca un episodio e parta il successivo mentre si dorme (vedi timer).
- **Riconoscimento degli episodi.** Leggere S01E02, 1x02 ed "Episodio 2" dai nomi, per ordinare la cartella, mostrare stagione ed episodio nel pannello playlist e nella scheda del prossimo episodio. È la base delle due idee sopra.
- **Timer di spegnimento.** Pausa dopo 15, 30, 60 minuti o alla fine dell'episodio; a fine playlist anche chiudi, sospendi o spegni il PC, con un conto alla rovescia annullabile di 30 secondi. Una voce nel menu Riproduzione.
- **Due sottotitoli insieme.** Seconda traccia sopra la prima (`secondary-sid` in libmpv). Con la traduzione che Lanterna ha già, diventa "originale + traduzione": utile a chi studia le lingue, e nessun altro lettore diffuso lo fa da solo.
- **Velocità ricordata.** Per chi guarda lezioni e podcast a 1,5×: la velocità resta tra un file e l'altro della stessa cartella, o ricordata per file come i ritardi. Da verificare prima: libmpv di solito mantiene la velocità al cambio di file, quindi forse manca solo la memoria dopo la chiusura.
- **Statistiche tecniche** (codec, risoluzione, HDR, bitrate, fotogrammi persi, decodifica hardware) con un tasto e nessuna voce di menu: libmpv ha già lo script `stats`. Serve anche a chi segnala un problema.

### Da valutare: utili ma con un costo in più

- **Sincronizzazione automatica dei sottotitoli.** Risolve i sottotitoli che scivolano (23,976 contro 25 fotogrammi al secondo), non solo quelli in ritardo fisso. Due strade: alass (programma Rust, licenza GPL-3.0, compatibile con quella di Lanterna) oppure allineare il file ai tempi del parlato che whisper già riconosce, senza nuove dipendenze. Va provata prima di decidere.
- **Sottotitoli da internet** (OpenSubtitles per impronta del file): API con chiave, limiti giornalieri e account dell'utente.
- **Immagine più nitida:** un interruttore con pochi profili (film, animazione) che carica shader di ingrandimento in libplacebo; da attivare solo su GPU adatte e da provare su file 720p e 1080p su schermo 4K. Licenze degli shader da verificare.
- **RTX Video Super Resolution:** esclusa il 18 dicembre, perché manca una GPU NVIDIA per provarla.
- **Telecomando dal telefono:** pagina web locale con codice QR, che riusa il server HTTP e la regola del firewall del cast.
- **Salva clip o GIF dal tratto A-B:** riusa l'`ffmpeg.exe` già incluso; copia senza ricodifica per le clip.
- **Apri un indirizzo** e **passthrough** (vedi sopra).

### Da non fare

- Locandine e dati da TMDB, Trakt: mandano a terzi i nomi dei file e portano Lanterna verso un media center.
- Estensioni o script degli utenti: sicurezza e assistenza, contro "pochi comandi".
- Dizionario sui sottotitoli: pubblico piccolo, costo alto; da riconsiderare solo dopo i due sottotitoli.
- Cambio della frequenza dello schermo, fluidità a 60 fps alla SVP, segnalibri: pochi utenti.
- Gesti del trackpad e pizzico per lo zoom: utili, ma per l'app macOS (Fase 4), non su Windows.

## Cosa fa Lanterna in più di VLC

- **Avvio:** circa 180 ms dal doppio clic al primo fotogramma, anche con un 4K HDR.
- **Ripresa senza domande**, con ritardi, tracce e rotazione del file; regole per non riprendere dall'inizio o dalla fine; audio solo dai 20 minuti in su (audiolibri).
- **Tracce scelte bene da sole:** lingue preferite prese da Windows, sottotitoli solo se forzati o se l'audio è in un'altra lingua.
- **Sottotitoli generati in locale** con whisper sulla GPU, e **tradotti** con un modello locale o un servizio compatibile OpenAI. VLC li ha mostrati nel 2025 e non li ha ancora rilasciati.
- **Televisori DLNA** con conversione sulla GPU e sottotitoli, che VLC per Windows non fa.
- **Sottotitoli sopra la barra dei comandi**, anche quelli ASS.
- **Anteprima a miniatura sulla barra**, con le tacche dei capitoli; tratto A-B visibile sulla barra.
- **Qualità dell'immagine:** `gpu-next` con libplacebo, HDR con bianco SDR allineato a Windows; Dolby Vision profilo 5 previsto con i colori giusti, da verificare.
- **Picture-in-Picture**, assente in VLC per desktop.
- **Video a 360°** con inerzia, bussola e riconoscimento automatico.
- **Musica e audiolibri:** finestra compatta con copertina, pannello "In riproduzione" di Windows.
- **Installazione e aggiornamenti:** nessun diritto di amministratore, aggiornamento silenzioso verificato, "Controlla ora", associazioni dei file proposte e non imposte.
- **Interfaccia ordinata:** tutte le funzioni nuove stanno nei sottomenu del loro argomento, ogni cambio mostra un messaggio sullo schermo, F1 elenca i tasti.
- **Accessibilità** dei comandi disegnati a mano tramite UI Automation.

## Note e incertezze

- Le stime d'uso non vengono da dati misurati. Per diverse idee degli altri lettori (timer, telecomando, statistiche, segnalibri) la popolarità è dedotta dal fatto che molti lettori le hanno, non da sondaggi.
- Lo stato di Lanterna viene dalla lettura del codice, non da una prova dell'app: "presente" vuol dire che il codice c'è.
- Le novità di VLC 4.0 (nuova interfaccia, libreria, anteprime sulla barra, DLNA, AirPlay) ridurranno alcuni vantaggi di Lanterna quando uscirà; la data non è annunciata.
- Fonti su VLC: [funzioni](https://www.videolan.org/vlc/features.html), [note della 3.0.0](https://www.videolan.org/vlc/releases/3.0.0.html), [note della 3.0.24](https://www.videolan.org/vlc/releases/3.0.24.html), [sottotitoli con l'IA](https://www.tomshardware.com/software/vlc-demoes-ai-generated-subtitles-as-it-hits-new-milestone-of-6-billion-downloads), [novità previste in 4.0](https://itsfoss.com/news/vlc-4-features/) (articolo del 2021).
- Fonti sugli altri lettori:
  - salta l'intro: [Infuse 8.4](https://firecore.com/blog/infuse-84-extras-intros-and-favorites), [Plex](https://support.plex.tv/articles/skip-content/), [Intro Skipper per Jellyfin](https://github.com/jeor/intro-skipper), [domande degli utenti Jellyfin](https://forum.jellyfin.org/t-intro-skipper-questions);
  - prossimo episodio: [Kodi Up Next](https://forum.kodi.tv/printthread.php?tid=336747), [richiesta degli utenti Emby](https://emby.media/community/topic/21943-netflix-style-next-up-notifications);
  - sottotitoli: [sincronizzazione automatica in mpv](https://github.com/dyphire/autosubsync-mpv), [fornitori di sottotitoli in IINA](https://docs.iina.io/pages/subtitle-providers), [SMPlayer e OpenSubtitles](https://www.softpedia.com/progChangelog/SMPlayer-Changelog-68718.html), [doppi sottotitoli in LLPlayer](https://github.com/umlx5h/LLPlayer);
  - altri lettori: [Movist Pro](https://setapp.com/apps/movist-pro), [MX Player](https://www.techspot.com/downloads/6678-mx-player-for-android.html), [PotPlayer](https://www.softpedia.com/reviews/windows/PotPlayer-Review-441465.shtml), [confronto degli shader di ingrandimento per mpv](https://artoriuz.github.io/blog/mpv_upscaling.html), [RTX Video Super Resolution in VLC](https://www.ghacks.net/2023/04/14/vlc-media-player-adds-nvidia-rtx-video-super-resolution-support/).
