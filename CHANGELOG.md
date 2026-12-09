# Changelog

All notable changes to Markdown Easy are documented here.
The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project
adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).
Entries are generated from [Conventional Commits](https://www.conventionalcommits.org/en/v1.0.0/).

## [0.8.0] - 2026-12-10

### Added

- **nav:** open linked documents in place with history trail

### Fixed

- **preview:** insert base path last so paths cannot expand tokens
- **history:** keep the starting document when the trail is capped
- **nav:** drop stale loads and keep edits made during a read
- **menu:** scroll long popovers so they open on small screens

## [0.7.0] - 2026-11-30

### Added

- WebKitGTK 6.0 preview with incremental block patching and GFM rendering.
- Full page width toggle, heading outline, search in reader mode and live reload.
- Automatic software rendering fallback for Xephyr/remote X11 and `--no-gpu`.
- `.deb` packaging and release workflow.
