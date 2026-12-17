# Contributing to Lanterna

Thanks for your interest! Lanterna is one official project, and contributions belong here rather than in forks.

## Where to start

- **Bugs:** open an [issue](https://github.com/Franz-89/lanterna-player/issues) using the template.
- **Questions and open-ended ideas:** use [GitHub Discussions](https://github.com/Franz-89/lanterna-player/discussions).
- **Anything non-trivial:** open an issue or discussion before writing code, so we can agree on the direction first.

## Pull requests

Pull requests are welcome. The maintainer reviews every PR and decides what is merged, and may ask for changes or decline a PR. Please:

- keep each PR focused on one change;
- write code, comments and commit messages in English;
- follow the "Development setup" section of the [README](README.md);
- run the core tests: `cargo test -p lanterna-core -- --test-threads=1`.

## Developer Certificate of Origin

Every commit must carry a `Signed-off-by: Name <email>` line, certifying the [Developer Certificate of Origin](https://developercertificate.org). Add it with `git commit -s`. A check on each PR fails if a commit is missing it.

## License and name

Contributions are licensed under GPL-3.0-or-later, like the rest of the project. The Lanterna name and logo are covered by [TRADEMARK.md](TRADEMARK.md).
