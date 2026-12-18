# Verifiche che servono all'utente

Cose che Claude non può fare da solo: ascolto, dispositivi fisici, voce dell'Assistente vocale. Si spuntano qui quando sono fatte; le prove riuscite vanno poi annotate nel piano.

## Trasmissione alla TV (3.L)

- [ ] Conversione con una scheda video NVIDIA (NVENC) e invio in 4K quando il video va convertito: il PC di prova ha una AMD.
- [ ] Google Cast (3.N): serve un dispositivo Google (Chromecast con Google TV o simile).

## Interfaccia (3.O)

- [ ] Assistente vocale sulla finestra di conferma (prova: `lanterna.exe --debug-ask` da una build di debug): legge il messaggio e i due pulsanti?
- [ ] Assistente vocale sul riquadro F1: legge il titolo, le righe ("Ctrl+O: Apri file") e il pulsante Chiudi?

## Funzioni di uso comune (3.P)

- [ ] Dialoghi più chiari: prova d'ascolto su un film vero, con uscita stereo e traccia 5.1; il filtro scelto è da confermare o correggere.
- [ ] Ritardo dell'audio con cuffie o casse Bluetooth.
- [ ] Uscita audio HDMI scelta dal menu Dispositivo.

## Release 0.5.0

- [ ] Aggiornamento automatico dalla 0.4.0 alla 0.5.0 sulla Lanterna installata: entro un giorno la si apre e la si chiude, poi da Impostazioni o dal pannello Informazioni si controlla che la versione sia 0.5.0.

## Release 0.6.0

- [ ] Aggiornamento automatico dalla 0.5.0 alla 0.6.0 (come per la 0.5.0).
- [ ] Un video girato col telefono in verticale si apre in una finestra verticale; un DVD o una registrazione TV interlacciata non mostra le righe "a pettine" nelle scene in movimento.

## Sottotitoli generati e tradotti (3.R)

- [ ] Genera sottotitoli su due o tre film veri (uno in italiano, uno in inglese, uno con molta musica o rumore): che le frasi siano sensate, a tempo, e che nei tratti di sola musica non compaiano frasi inventate.
- [ ] Traduci in italiano i sottotitoli inglesi di un film: che la traduzione locale sia accettabile come "traduzione approssimativa".
- [ ] Se hai una chiave di un servizio online (OpenAI, Gemini o Claude): Impostazioni ▸ Servizio di traduzione online, inserisci la chiave, Testa, poi traduci un film e confronta con la traduzione locale.
- [ ] Inizia una trasmissione al televisore mentre i sottotitoli si stanno generando: la generazione deve fermarsi.
- [ ] Trasmetti al televisore un MKV con sottotitoli ASS stilizzati (anime o cartelli colorati), accendi Sottotitoli ▸ "Mantieni lo stile dei sottotitoli": lo stile deve comparire sul televisore.

## Traduzione automatica dei sottotitoli (3.U)

- [ ] Imposta l'italiano come lingua preferita dei sottotitoli, metti Sottotitoli su «Sempre» e lascia spenta la traduzione automatica. Apri un film vero con soli sottotitoli inglesi incorporati e controlla che Lanterna proponga di tradurli in italiano. Apri un film con sottotitoli già in italiano e controlla che la domanda non compaia.
- [ ] Su un altro film in inglese, genera i sottotitoli dal menu. La domanda deve comparire quando Lanterna riconosce l'inglese. Con la traduzione automatica già attiva e il motore pronto, la traduzione deve partire da sola.
- [ ] Rispondi «No», poi riapri lo stesso film senza chiudere Lanterna. La domanda non deve tornare. Su un altro film, spunta «Non chiedere più» e rispondi «No». Riapri Lanterna e prova un altro film in inglese. La domanda deve restare nascosta e la traduzione manuale deve essere disponibile.
- [ ] Con un profilo in cui la domanda è ancora attiva e il motore non è configurato, rispondi «Sì, traduci» e annulla la configurazione. Controlla in Impostazioni che la traduzione automatica sia di nuovo spenta.
- [ ] Completa la configurazione e lascia partire la traduzione automatica. Durante l'attesa si deve vedere l'indicatore e non si devono vedere i sottotitoli originali. Appena arrivano le prime righe in italiano, controlla che siano visibili. Salta avanti in un punto ancora da tradurre e controlla che l'indicatore ricompaia fino all'arrivo della traduzione.
- [ ] Riapri un film con una traduzione già salvata. Con l'opzione attiva, la traccia tradotta deve essere selezionata e visibile da subito. Con l'opzione spenta, deve comparire nel menu delle tracce senza essere selezionata automaticamente. Durante una traduzione, scegli a mano un'altra traccia e controlla che Lanterna rispetti la scelta.

## Release 0.7.0

- [ ] Aggiornamento automatico dalla 0.6.0 alla 0.7.0 (come per le versioni precedenti).

## Release 0.7.1

- [ ] Aggiornamento automatico dalla 0.7.0 alla 0.7.1 (come per le versioni precedenti).
- [ ] Pulsante "Controlla ora" in Impostazioni ▸ Aggiornamenti: con una versione più vecchia installata trova e scarica la nuova, e la installa quando si chiude Lanterna, anche con gli aggiornamenti automatici spenti.
- [ ] Dopo l'aggiornamento da una 0.4.0, un DVD o una registrazione TV (per esempio un file VOB) non mostra più le righe "a pettine" nelle scene in movimento.

## Rimasti aperti nel piano e che dipendono da te

- [ ] Barra delle applicazioni (fase 3, Windows): guardare le icone dei pulsanti nell'anteprima e l'avanzamento sul pulsante di Lanterna. Su questo PC la barra è nascosta; lo script pronto è `windows/tools/check-taskbar.ps1`.
- [ ] Certificato di firma del codice: acquistarlo, poi si firmano installer e programma per la prima versione pubblica.
- [ ] Fase 4 (macOS) e binding UniFFI per Swift: servono il Mac per compilare e provare.
