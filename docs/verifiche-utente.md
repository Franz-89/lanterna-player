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
