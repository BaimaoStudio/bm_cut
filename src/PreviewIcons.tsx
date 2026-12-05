import { FileText, Github, Globe } from 'lucide-react';
import { websiteTitle } from './workspace-model';

// Keep bookmark previews local. Opening the drawer should never contact a saved site.
export function SiteIcon({ url }: { url: string }) {
  const host = websiteTitle(url).replace(/^www\./, '');
  switch (host) {
    case 'github.com': return <Github/>;
    case 'figma.com': return <svg viewBox="0 0 16 22" fill="none" stroke="none" aria-hidden="true">
      <path fill="#ed5a37" d="M4 0H8V7.33H4A3.665 3.665 0 0 1 4 0Z"/>
      <path fill="#f28a80" d="M8 0H12A3.665 3.665 0 0 1 12 7.33H8Z"/>
      <path fill="#9e65f2" d="M4 7.33H8V14.66H4A3.665 3.665 0 0 1 4 7.33Z"/>
      <circle cx="11.665" cy="11" r="3.665" fill="#1eb0eb"/>
      <path fill="#0aba83" d="M4 14.66H8V18.3A3.83 3.7 0 1 1 4 14.66Z"/>
    </svg>;
    case 'notion.so':
    case 'notion.com': return <svg viewBox="0 0 20 21" aria-hidden="true">
      <path d="M1 2 14 1l5 3v15L5 20l-4-3Z" fill="#fff" stroke="currentColor" strokeLinejoin="round"/>
      <path d="m1 2 4 3 14-1M5 5v15" stroke="currentColor" fill="none"/>
      <text x="7" y="16.5" fontWeight="bold" fontFamily="Georgia" fontSize="13" fill="currentColor">N</text>
    </svg>;
    case 'unsplash.com': return <svg viewBox="0 0 24 24" aria-hidden="true">
      <path fill="currentColor" d="M8 0h8v7H8zM0 11h7v6h10v-6h7v13H0Z"/>
    </svg>;
    default: return <Globe/>;
  }
}

const formats: [RegExp, string, string][] = [
  [/\.pdf$/i, 'PDF', '#ad5249'],
  [/\.(xlsx?|csv)$/i, 'XLS', '#357460'],
  [/\.(zip|rar|7z|tar|gz)$/i, 'ZIP', '#78658b'],
  [/\.(docx?|rtf)$/i, 'DOC', '#466f9a'],
  [/\.pptx?$/i, 'PPT', '#ac5734'],
];

export function DocumentIcon({ name }: { name: string }) {
  const format = formats.find(([pattern]) => pattern.test(name));
  if (!format) return <FileText className="file-icon"/>;
  return <svg className="file-icon" viewBox="0 0 36 40" fill="none" aria-hidden="true">
    <path d="M9 1h14L33 11v24a4 4 0 0 1-4 4H9a4 4 0 0 1-4-4V5a4 4 0 0 1 4-4Z" fill="#fff" stroke="#243046" strokeOpacity=".12"/>
    <path d="M23 1v6a4 4 0 0 0 4 4h6" stroke="#243046" strokeOpacity=".1" fill="#e5e9ef"/>
    <rect y="17" width="28" height="14" rx="3.5" fill={format[2]}/>
    <text x="14" y="27.5" fill="white" fontFamily="Segoe UI" fontWeight="600" fontSize="10" textAnchor="middle">{format[1]}</text>
  </svg>;
}
