'use strict';
document.body.classList.add('interactive');
const q = (selector) => document.querySelector(selector);
const pages = [...document.querySelectorAll('main .page')];
const jump = q('#jump');
let here = 0;
function locate() {
    const threshold = Math.min(0.36 * innerHeight, 270);
    here = Math.max(0, pages.findLastIndex(page => page.getBoundingClientRect().top <= threshold));
    if (innerHeight + scrollY >= document.documentElement.scrollHeight - 2) here = pages.length - 1;
    if (document.activeElement !== jump) jump.value = pages[here].id;
    q('#prev').disabled = here === 0;
    q('#next').disabled = here === pages.length - 1;
}
function flip(delta) {
    const dest = pages[here + delta];
    if (dest) {
        location.hash = dest.id;
        jump.value = dest.id;
    }
}
q('#prev').addEventListener('click', () => flip(-1));
q('#next').addEventListener('click', () => flip(1));
jump.addEventListener('change', () => { location.hash = jump.value; });
document.addEventListener('keydown', ev => {
    if (ev.metaKey || ev.altKey || ev.ctrlKey || ev.shiftKey ||
        ev.target.closest('input,select,button,textarea,[contenteditable]')) return;
    if (ev.key === 'ArrowLeft') flip(-1);
    if (ev.key === 'ArrowRight') flip(1);
});
addEventListener('scroll', locate, {passive:true});
addEventListener('resize', locate);
locate();

let clearTimer;
async function copyColor(ev) {
    const color = ev.currentTarget.dataset.copy;
    const notice = q('#notice');
    try {
        await navigator.clipboard.writeText(color);
        notice.textContent = color + ' copied';
    } catch {
        notice.textContent = 'Select and copy ' + color;
        const range = document.createRange();
        range.selectNodeContents(this.querySelector('span'));
        const selection = window.getSelection();
        selection.removeAllRanges();
        selection.addRange(range);
    }
    clearTimeout(clearTimer);
    clearTimer = setTimeout(() => { notice.textContent = ''; }, 2500);
}
for (const el of document.querySelectorAll('[data-copy]')) {
    el.title = 'Copy ' + el.dataset.copy;
    el.addEventListener('click', copyColor);
}
q('#toggle-layers').addEventListener('click', function () {
    const open = q('#motion-study').classList.toggle('open');
    this.textContent = open ? 'Gather the layers' : 'Spread the layers';
    this.setAttribute('aria-pressed', String(open));
});
q('.theme').addEventListener('click', function () {
    const container = q('.play');
    const dark = container.dataset.afTheme === 'light';
    container.dataset.afTheme = dark ? 'dark' : 'light';
    this.setAttribute('aria-pressed', String(dark));
});
const formats = new Map([
    ['zip', {icon: 'art/files/zip.svg', copy: 'A zipper marks a ZIP archive.'}],
    ['7z', {icon: 'art/files/7z.svg', copy: 'A numeral marks a 7z archive.'}],
    ['tar', {icon: 'art/files/tar.svg', copy: 'A tied bundle marks a TAR archive.'}],
]);
q('#archive-choice').addEventListener('change', function () {
    const format = formats.get(this.value);
    if (!format) return;
    q('#format-copy').textContent = format.copy;
    q('#format-icon').src = format.icon;
});

// Print links to a known source tree. Absolute file: URLs would disclose the
// reader's local directories and make downloads unusable on another machine.
// Local files have opaque origins in some browsers. Keep the page in
// place if the browser previews an asset instead of downloading it.
if (location.protocol === 'file:') {
    for (const a of document.querySelectorAll('a[download]')) {
        a.target = '_blank';
        a.rel = 'noopener';
    }
}
const originals = new Map();
addEventListener('beforeprint', () => {
    const rev = new URLSearchParams(location.search).get('revision') || '';
    const ref = /^[a-f0-9]{40}$/.test(rev) ? rev : 'p2/batch-6';
    const root = 'https://github.com/stokaro/arcforge/blob/' + ref + '/';
    for (const a of document.querySelectorAll('a[href]')) {
        const path = a.getAttribute('href');
        if (/^(#|https:)/.test(path)) continue;
        originals.set(a, path);
        a.href = new URL(path, root + 'assets/brand/guide/').href;
    }
});
addEventListener('afterprint', () => {
    for (const [a, path] of originals) a.setAttribute('href', path);
    originals.clear();
});
