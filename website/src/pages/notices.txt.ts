import license from '../../../LICENSE.md?raw';
import logo from '../../../assets/logo-notice.txt?raw';
import manrope from '../../../assets/fonts/OFL.txt?raw';
import tabler from '../../../assets/icons/LICENSE?raw';
import { repository } from '../lib/releases';

export function GET() {
  const notices = [
    `ClippRS website and Slint dashboard preview\nSource: ${repository}\n${license}`,
    logo,
    'Manrope\n' + manrope,
    'Tabler Icons\n' + tabler,
  ];
  return new Response(notices.join('\n\n'), {
    headers: { 'Content-Type': 'text/plain; charset=utf-8' },
  });
}
