/** What the lasso's bar and the file helper's card share: a solid light card in its own shadow root. */
import { DROP_CSS } from '../shared/drop';

export const CARD_CSS = `
:host { all: initial; }
* { box-sizing: border-box; }
${DROP_CSS}
.card {
  display: flex; align-items: center; gap: 13px; padding: 12px 14px; border-radius: 26px;
  background: #f8fbfe; border: 1px solid #c6d8ec; color: #12304a;
  box-shadow: 0 14px 40px rgba(20, 50, 90, .26);
  font: 500 13px/1.35 "Plus Jakarta Sans", ui-sans-serif, system-ui, -apple-system, "Segoe UI", Roboto, "Helvetica Neue", Arial, sans-serif;
  -webkit-font-smoothing: antialiased;
}
.tx { min-width: 0; flex: 1; }
.tx b { display: block; font-size: 14.5px; font-weight: 700; }
.tx span { display: block; color: #465a6d; overflow: hidden; text-overflow: ellipsis; }
button { font: inherit; color: inherit; cursor: pointer; }
.b { height: 40px; padding: 0 17px; border: 1px solid #c6d8ec; border-radius: 20px; background: #ffffff; font-weight: 600; white-space: nowrap; }
.b:hover { background: #e3effd; }
.b.primary { border-color: #1f70dc; background: #1f70dc; color: #ffffff; font-weight: 700; }
.b.primary:hover { background: #1a62c4; }
.b:disabled { opacity: .45; cursor: default; }
button:focus-visible, input:focus-visible { outline: 3px solid #8db8ea; outline-offset: 2px; }
.zip { display: flex; align-items: center; gap: 6px; font-weight: 600; white-space: nowrap; cursor: pointer; }
.zip input { width: 17px; height: 17px; margin: 0; accent-color: #1f70dc; }
`;

export const esc = (s: string): string => s.replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' })[c]!);
