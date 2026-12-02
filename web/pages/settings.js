import { el } from '../app.js';

export function mountSettings(root) {
  root.append(el('div', { class: 'empty' }, el('p', {}, 'まだ作っていません')));
}
