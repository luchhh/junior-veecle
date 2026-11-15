# Agent Instructions

## Git workflow

Direct pushes to `main` are blocked. Always use a branch and open a PR.

```bash
git checkout -b your-branch
git push -u origin your-branch
gh pr create
```

Merging to `main` triggers the production deploy automatically via GitHub Actions.

## Architecture

See [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) for how the code is split: the rules in `core/` (`junior-core`), the actors and I/O in `shell/` (`junior-veecle`), by feature. Include only architecture information related, avoid including product information as much as possible.

## Private prompt

Junior's character and personal text about the people it lives with go in `~/.junior/about.md` on the Pi (or the path in `JUNIOR_ABOUT`), never in `prompts/system.md`: this repo is public. See [prompts/README.md](prompts/README.md).
