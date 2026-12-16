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

## Fase 3: rifinitura e verifica
- [ ] Codex `gpt-6.3-astra` rifinisce l'aspetto
- [ ] Gate della taste-skill di nuovo verde dopo la rifinitura
- [ ] Verifica del sito pubblicato in Chrome (desktop e mobile, pulsante di download)
