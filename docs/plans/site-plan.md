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
- [x] Comprare un dominio (`lanternaplayer.com`, internet.bs) e collegarlo a GitHub Pages (DNS, dominio verificato, HTTPS)
- [x] Aggiungere al sito il download per macOS (.dmg universale, macOS 14+)
- [x] Ricompilare l'installer Windows con la libmpv LGPL e sostituirlo nella bozza (commit 6a4154b del repo lanterna, 17,8 MB)
- Lo script di build di libmpv è pubblicato in `libmpv/` di questo repo: tenerlo allineato a `windows/tools/build-libmpv.sh`
- [ ] Creare sul Mac `Lanterna-0.1.0-macOS-universal.dmg` e caricarlo nella bozza
- [ ] Pubblicare la release 0.1.0
- [ ] Unire la PR #1 su `main` (README completo sulla pagina del repo)
