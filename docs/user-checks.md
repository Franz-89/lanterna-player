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
- [ ] Inizia una trasmissione al televisore mentre i sottotitoli si stanno generando: la generazione deve fermarsi.
- [ ] Trasmetti al televisore un MKV con sottotitoli ASS stilizzati (anime o cartelli colorati), accendi Sottotitoli ▸ "Mantieni lo stile dei sottotitoli": lo stile deve comparire sul televisore.

## Traduzione automatica dei sottotitoli (3.U)

- [ ] Imposta l'italiano come lingua preferita dei sottotitoli, metti Sottotitoli su «Sempre» e lascia spenta la traduzione automatica. Apri un film vero con soli sottotitoli inglesi incorporati e controlla che Lanterna proponga di tradurli in italiano. Apri un film con sottotitoli già in italiano e controlla che la domanda non compaia.
- [ ] Su un altro film in inglese, genera i sottotitoli dal menu. La domanda deve comparire quando Lanterna riconosce l'inglese. Con la traduzione automatica già attiva e il motore pronto, la traduzione deve partire da sola.
- [ ] Rispondi «No», poi riapri lo stesso film senza chiudere Lanterna. La domanda non deve tornare. Su un altro film, spunta «Non chiedere più» e rispondi «No». Riapri Lanterna e prova un altro film in inglese. La domanda deve restare nascosta e la traduzione manuale deve essere disponibile.
- [ ] Con un profilo in cui la domanda è ancora attiva e il motore non è configurato, rispondi «Sì, traduci» e annulla la configurazione. Controlla in Impostazioni che la traduzione automatica sia di nuovo spenta.
- [ ] Completa la configurazione e lascia partire la traduzione automatica. Durante l'attesa si deve vedere l'indicatore e non si devono vedere i sottotitoli originali. Appena arrivano le prime righe in italiano, controlla che siano visibili. Salta avanti in un punto ancora da tradurre e controlla che l'indicatore ricompaia fino all'arrivo della traduzione.
- [ ] Riapri un film con una traduzione già salvata. Con l'opzione attiva, la traccia tradotta deve essere selezionata e visibile da subito. Con l'opzione spenta, deve comparire nel menu delle tracce senza essere selezionata automaticamente. Durante una traduzione, scegli a mano un'altra traccia e controlla che Lanterna rispetti la scelta.

## Modelli di traduzione (3.V)

- [ ] Impostazioni ▸ Sottotitoli: compaiono, in quest'ordine, "Modello dei sottotitoli generati", "Scheda grafica" (nome e memoria della scheda, oppure "Nessuna scheda grafica per l'IA: la traduzione usa il processore"), "Modello di traduzione" (Automatico / Leggero / Accurato) e "Traduci automaticamente i sottotitoli". Non c'è più nessuna riga sui servizi online, sulle chiavi o sul credito.
- [ ] Su un PC con una scheda grafica dedicata da 8 GB: "Accurato" si può scegliere e la riga avvisa che può rallentare mentre si generano i sottotitoli; con "Automatico" Lanterna usa il modello Leggero.
- [ ] Su un PC con una scheda grafica integrata o senza scheda: la riga "Scheda grafica" dice che la traduzione usa il processore; "Accurato" è attenuato, non si seleziona e la riga dà il motivo (serve una scheda con 7,5 GB); "Accurato" del modello dei sottotitoli generati è attenuato se non c'è scheda o ha meno di 2 GB.
- [ ] Su un portatile con due schede (integrata e dedicata): la scheda riportata è quella dedicata; durante una traduzione e durante la generazione dei sottotitoli, Gestione attività mostra il carico sulla stessa scheda dedicata e non su quella integrata.
- [ ] Traduzione sul processore (PC senza scheda dedicata, o con quella dedicata disattivata): dopo il download del modello Leggero compare la riga "Controllo del processore" con il risultato (per esempio "11 s per 10 righe: OK") e il pulsante "Ripeti"; la prova dura al massimo una ventina di secondi e non si ripete a ogni avvio.
- [ ] Su un PC troppo lento per la traduzione sul processore: dopo la prova (oltre 20 s per 10 righe) compare la domanda "Elimina il modello" / "Tieni", con "Elimina il modello" già selezionato; la traduzione automatica resta spenta e la riga del controllo mostra "troppo lento". Se il processore non ha AVX2 o ha meno di 4 processori logici o 4 GB di RAM, non parte nessun download e il messaggio dice quale requisito manca.
- [ ] Traduci in italiano i sottotitoli inglesi di un film con il modello scelto: la traduzione è sensata e a tempo. Prova una volta con la rete esterna scollegata (modelli già scaricati): le righe nuove si traducono comunque.
- [ ] Al primo avvio dopo l'aggiornamento, su un PC dove in passato era stata salvata una chiave di traduzione online: la chiave non c'è più in Windows ▸ Gestione credenziali ▸ Credenziali Windows (voci "Lanterna/translation…"). Se c'era il vecchio modello di traduzione (Gemma), sparisce solo dopo che il nuovo è stato scaricato e verificato, e la conferma del download lo dice.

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
