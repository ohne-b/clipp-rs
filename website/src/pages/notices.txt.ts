import license from '../../../LICENSE.md?raw';
import logo from '../../../assets/logo-notice.txt?raw';
import manrope from '../../../assets/fonts/OFL.txt?raw';
import tabler from '../../../assets/icons/LICENSE?raw';
import { repository } from '../lib/releases';

const media = `Sample media

Mountain pass
2021 MCLAREN SABER | FORZA HORIZON 6 - (REALISTIC DRIVING) 4kGAMEPLAY.
Unvoiced Driver • https://www.youtube.com/watch?v=b0kuuDL45So

Tunnel run and LaFerrari
Forza Horizon 2 PC PORT LaFerrari 4k 60fps nocommentary
Klen • https://www.youtube.com/watch?v=hNTi9YfHhn0

Both clips and their stills were excerpted, cropped, resized and re-encoded.
Each clip retains its original game audio with level adjustments and short fades.
Creative Commons Attribution 4.0 • https://creativecommons.org/licenses/by/4.0/

At the summit and Night flight
Veloren 0.17 screenshots by Antimundo, resized and converted to WebP
CC0 1.0 • https://creativecommons.org/publicdomain/zero/1.0/
https://commons.wikimedia.org/wiki/File:Veloren-0.17-screenshot-sunset.jpg
https://commons.wikimedia.org/wiki/File:Veloren-0.17-screenshot-nightfly.jpg`;

export function GET() {
  const notices = [
    media,
    `ClippRS website and Slint dashboard preview\nSource: ${repository}\n${license}`,
    logo,
    'Manrope\n' + manrope,
    'Tabler Icons\n' + tabler,
  ];
  return new Response(notices.join('\n\n'), {
    headers: { 'Content-Type': 'text/plain; charset=utf-8' },
  });
}
