import license from '../../../LICENSE.md?raw';
import logo from '../../../assets/logo-notice.txt?raw';
import manrope from '../../../assets/fonts/OFL.txt?raw';
import tabler from '../../../assets/icons/LICENSE?raw';
import { repository } from '../lib/releases';

const media = `Sample media

Riviera drive, Dirt roads and Lotus Esprit V8
Forza Horizon 2 – La Pack de Voitures NAPA Chassis, Xbox FR
In-game footage and stills were cropped, cut, retimed, sharpened and re-encoded.
The promotional soundtrack was removed.
https://www.youtube.com/watch?v=Hs_JQBvqfww
https://commons.wikimedia.org/wiki/File:Forza_Horizon_2_–_La_Pack_de_Voitures_NAPA_Chassis.webm
Creative Commons Attribution 3.0 • https://creativecommons.org/licenses/by/3.0/

Driving audio for Riviera drive and Dirt roads
Forza Horizon 2 Xbox 360 PAL Gameplay, Microsoft Xbox 360
In-game driving sounds were excerpted, crossfaded and level-adjusted.
https://archive.org/details/forza-horizon-2-xbox-360-pal-gameplay-demostration-in-4-k-60-fps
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
