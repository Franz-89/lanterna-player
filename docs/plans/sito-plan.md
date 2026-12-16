# Piano: sito di download di Lanterna

- Repo pubblico `Franz-89/lanterna-player`: sito statico in `site/` pubblicato con GitHub Pages, release dell'installer nelle GitHub Releases dello stesso repo.
- Dominio: `lanterna.com`, `lanterna.app`, `.video`, `.tv`, `.dev` sono presi; liberi (verifica RDAP 2026-12-16) `lanternaplayer.com`, `lanterna-player.com`, `uselanterna.com`, `lanternaapp.com`, `lanternaplayer.app`. L'acquisto spetta all'utente.
- Il codice lo scrive Gemini seguendo la taste-skill; la rifinitura estetica la fa Codex `gpt-6.3-astra`.

## Fase 1: preparazione
- [x] Raccogliere i fatti su Lanterna (funzioni, numeri, aspetto dell'interfaccia)
- [x] Verificare i domini alternativi
- [x] Creare il repo pubblico e il brief

## Fase 2: costruzione
- [x] Gemini costruisce `site/index.html` con la taste-skill fino al gate
- [x] Workflow GitHub Pages che pubblica `site/`
- [x] Release 0.1.0 in bozza con l'installer allegato

## Fase 3: video, confronto con VLC e correzioni
- [x] Test completo del sito pubblicato (desktop, 768, 390, 320)
- [x] Benchmark avvio fino al primo fotogramma, Lanterna contro VLC 3.0.24 (30% e 32% più veloce, un solo PC)
- [x] Video tour Remotion con musica ElevenLabs, riprodotto nel player dell'hero
- [x] Sezione velocità in percentuale con nota sul singolo PC
- [x] Correzioni dei problemi trovati nei test

## Fase 4: rifinitura e verifica
- [x] Rifinitura estetica con Codex `gpt-6.3-astra` (interrotta dalla quota; ritocchi finali fatti da Claude su richiesta)
- [x] Gate della taste-skill: PASS
- [x] Verifica del sito pubblicato in Chrome (desktop e mobile)

## Fase 5: lancio
- [ ] Pubblicare la release 0.1.0 (ora in bozza) dopo la decisione sulla licenza di libmpv
- [ ] Comprare un dominio (consigliato `lanternaplayer.com`) e collegarlo a GitHub Pages
