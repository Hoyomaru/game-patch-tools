import { el } from '../app.js';

export function mountUpdates(root) {
  root.append(el('div', { class: 'empty' }, el('p', {}, 'まだ作っていません')));
}
