<p align="center">
  <img src="assets/clipp.svg" alt="clipp-rs logo" width="128" height="128">
</p>

<h1 align="center">clipp-rs</h1>

<p align="center">A local screen recorder and clip library for Windows, Linux and macOS.</p>

<p align="center">
  <a href="LICENSE.md"><img src="https://img.shields.io/badge/license-GPLv3-30A46C?style=flat-square" alt="License: GPLv3"></a>
  <a href="https://discord.gg/fX5yC8CduV"><img src="https://img.shields.io/badge/Discord-5865F2?style=flat-square&amp;logo=discord&amp;logoColor=white" alt="Join Discord"></a>
  <a href="https://github.com/ohne-b/clipp-rs/releases"><img src="https://img.shields.io/badge/Download-30A46C?style=flat-square&amp;logo=github&amp;logoColor=white" alt="Download clipp-rs"></a>
</p>

![The clipp-rs library with clips from Forza Horizon 5, Firewatch, Rocket League and Grand Theft Auto V](.github/assets/library.webp)

<details>
<summary><strong>More screenshots (3)</strong></summary>

![Six games in the wide library view, including Arena Breakout: Infinite and ARK: Survival Evolved](.github/assets/library-wide.webp)

<p>
  <a href=".github/assets/editor-firewatch.webp"><img src=".github/assets/editor-firewatch.webp" width="49%" alt="Trimming a Firewatch clip on the timeline"></a>
  <a href=".github/assets/editor-gta-v.webp"><img src=".github/assets/editor-gta-v.webp" width="49%" alt="Selecting part of a Grand Theft Auto V helicopter flight in the clip editor"></a>
</p>
</details>

Press **F8** to save recent footage, **Alt+F7** (**Option+F7** on Mac) to record a session or **F7**
to take a screenshot. Browse by game and hover over clips to preview them.
Closing the dashboard keeps the recorder running. Your library stays on your computer.

## Get started

Windows 11 or Windows 10 22H2 (experimental), x64. See [Releases](https://github.com/ohne-b/clipp-rs/releases)
and the [installation guide](docs/installation.md).
The [Linux preview](docs/linux.md) supports Wayland and X11 on x86-64.
The [Mac preview](docs/macos.md) runs on macOS 15+ on Apple silicon and Intel.

[Documentation](docs/README.md) covers recording, shortcuts, playback and backups.

## More projects

[crosshair-rs](https://github.com/ohne-b/crosshair-rs) is a customizable crosshair overlay for Windows.

[See all my projects](https://ohne-b.github.io/)

## RAM usage

<picture>
  <source media="(prefers-color-scheme: dark)" srcset=".github/assets/ram-comparison-dark.png">
  <img src=".github/assets/ram-comparison.png" width="800" alt="Approximate RAM in MB with the dashboard open and closed, respectively. clipp-rs 80 and 70, PalaClips 220 and 55, OBS Studio 280 and 280, Medal.tv 510 and 530, Outplayed 1200 and 620.">
</picture>

## Contributing

See [Contributing](docs/CONTRIBUTING.md) for builds and tests.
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

<a href="https://www.opensourcealternatives.to"><img src="https://www.opensourcealternatives.to/badge-osa.svg" alt="As seen on Open Source Alternatives"></a>

> [!NOTE]
> I created clipp-rs with help from AI.
