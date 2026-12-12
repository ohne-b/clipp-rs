import license from '../../../LICENSE.md?raw';
import logo from '../../../assets/logo-notice.txt?raw';
import manrope from '../../../assets/fonts/OFL.txt?raw';
import tabler from '../../../assets/icons/LICENSE?raw';
import { repository } from '../lib/releases';

const media = `Sample media

The two Project CARS clips and their posters are edited excerpts of the
following videos. Footage was trimmed, resequenced, slowed down, scaled
and re-encoded. Sound was excerpted, faded and mixed at a lower volume.
The Pagani still is a frame from the announcement trailer.
Creative Commons Attribution 3.0 • https://creativecommons.org/licenses/by/3.0/

Sunset run
Project CARS - The World Is Yours, Bandai Namco Entertainment America
https://commons.wikimedia.org/wiki/File:Project_CARS_-_The_World_Is_Yours.webm

Sunset run and Drift practice
Project CARS - Stanceworks Track Expansion (DLC 8), BANDAI NAMCO Europe
https://commons.wikimedia.org/wiki/File:Project_CARS_-_Stanceworks_Track_Expansion_(DLC_8).webm

Pagani Huayra
Project CARS - Game of the Year Edition - Announcement Trailer, BANDAI NAMCO Europe
https://commons.wikimedia.org/wiki/File:Project_CARS_-_Game_of_the_Year_Edition_-_Announcement_Trailer.webm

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
