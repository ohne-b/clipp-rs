<p align="center">
  <img src="assets/clipp.svg" alt="clipp-rs logo" width="128" height="128">
</p>

<h1 align="center">clipp-rs</h1>

<p align="center">A local screen recorder and clip library for Windows.</p>

<p align="center">
  <img src=".github/assets/windows-x64.svg" alt="Windows 11 x64">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-GPLv3-F97316?style=flat-square" alt="License: GPLv3"></a>
</p>

![clipp-rs library with three recorded Freedoom levels](.github/assets/library.webp)

Press **F8** to save recent footage, **Alt+F7** to record a session or **F7**
to take a screenshot. Browse by game and hover over clips to preview them.
Closing the dashboard keeps the recorder running. Your library stays on your PC.

## Get started

Run the Windows x64 setup EXE and open **clipp-rs** from Start. Choose a window
or display in **Settings**, then turn on **Replay**. [Installation](docs/installation.md)

[Documentation](docs/README.md) covers recording, shortcuts, playback and backups.

## RAM usage

<img src=".github/assets/ram-comparison.png" width="720" alt="Idle private working set with three clips: 14.1 MiB with the dashboard open and 2.0 MiB after closing it.">

Median private working set on a private Windows desktop with three clips and
capture off. [Measurements and recording benchmarks](docs/verification.md)

## Contributing

See [Contributing](docs/CONTRIBUTING.md) for the Windows build and tests.

## License and credits

clipp-rs is licensed under the [GNU General Public License, version 3 only](LICENSE).
The green play logo adapts the Rust Foundation’s gear. The dashboard uses Slint,
Manrope and Tabler Icons. [Artwork and third-party licenses](NOTICE.md)

<a href="https://slint.dev/">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/MadeWithSlint-dark.svg">
    <img src="assets/MadeWithSlint-light.svg" alt="Made with Slint" width="132">
  </picture>
</a>
