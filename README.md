<p align="center">
  <img src="assets/clipp.svg" alt="clipp-rs logo" width="128" height="128">
</p>

<h1 align="center">clipp-rs</h1>

<p align="center">A local screen recorder and clip library for Windows.</p>

<p align="center">
  <a href="LICENSE.md"><img src="https://img.shields.io/badge/license-GPLv3-30A46C?style=flat-square" alt="License: GPLv3"></a>
  <a href="https://github.com/ohne-b/clipp-rs/releases"><img src="https://img.shields.io/badge/Download-F97316?style=flat-square&amp;logo=github&amp;logoColor=white" alt="Download clipp-rs for Windows 11 x64"></a>
</p>

![clipp-rs library with four sample clips](.github/assets/library.png)

Press **F8** to save recent footage, **Alt+F7** to record a session or **F7**
to take a screenshot. Browse by game and hover over clips to preview them.
Closing the dashboard keeps the recorder running. Your library stays on your PC.

## Get started

Windows 11, x64. See [Releases](https://github.com/ohne-b/clipp-rs/releases)
and the [installation guide](docs/installation.md).

[Documentation](docs/README.md) covers recording, shortcuts, playback and backups.

## RAM usage

<img src=".github/assets/ram-comparison.png" width="720" alt="Idle private working set with three clips: 14.1 MiB with the dashboard open and 2.0 MiB after closing it.">

Median private working set on a private Windows desktop with three clips and
capture off.

## Contributing

See [Contributing](docs/CONTRIBUTING.md) for the Windows build and tests.
[Report a bug](https://github.com/ohne-b/clipp-rs/issues) with your version and steps to reproduce it.

<details>
<summary>Support clipp-rs with Monero (XMR)</summary>

![Donate with XMR on Monero](.github/assets/donate-xmr-monero.svg)

`841qM7QZEutVqxLPwMf2iqPUoGxDVUWpKPQYETyqnRChTRfPFkkxL3vZCc38dvzZHZEkSUVV3hHfgAMtHcZcEKnPU4An1Eg`

</details>

## License and credits

clipp-rs is licensed under the [GNU General Public License, version 3 only](LICENSE.md).
The green play logo adapts the Rust Foundation’s gear. The dashboard uses Slint,
Manrope and Tabler Icons. [Artwork and third-party licenses](NOTICE.md)

<a href="https://slint.dev/">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/MadeWithSlint-dark.svg">
    <img src="assets/MadeWithSlint-light.svg" alt="Made with Slint" width="132">
  </picture>
</a>
