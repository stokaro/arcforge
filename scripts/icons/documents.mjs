// Outline lettering and pictograms for ArcForge's document icons.
// Coordinates are independent of any installed font or desktop icon theme.
const alphabet = {
    A: 'M0 10 3.5 0 7 10M1.4 6.5H5.6', B: 'M0 0H4Q6.6 0 6.6 2.5T4 5H0V0V10H4.4Q7 10 7 7.5T4.4 5H0',
    C: 'M7 2Q6 0 3.5 0Q0 0 0 5T3.5 10Q6 10 7 8', D: 'M0 0H3Q7 0 7 5T3 10H0Z',
    E: 'M6.5 0H0V10H6.5M0 5H5.4', F: 'M6.5 0H0V10M0 5H5.4',
    G: 'M7 2Q6 0 3.5 0Q0 0 0 5T3.5 10Q6 10 7 9V5.5H4.4', H: 'M0 0V10M7 0V10M0 5H7',
    I: 'M0 0V10', J: 'M6 0V7Q6 10 3 10Q0 10 0 7', K: 'M0 0V10M7 0 0 6M2.8 3.6 7 10',
    L: 'M0 0V10H6', M: 'M0 10V0L4 7 8 0V10', N: 'M0 10V0L7 10V0',
    O: 'M3.5 0Q0 0 0 5T3.5 10T7 5T3.5 0Z', P: 'M0 10V0H3.5Q7 0 7 3T3.5 6H0',
    Q: 'M3.5 0Q0 0 0 5T3.5 10T7 5T3.5 0ZM4.5 7.4 7.5 10.5',
    R: 'M0 10V0H3.5Q7 0 7 2.8T3.5 5.6H0M4 5.6 7 10',
    S: 'M6.5 1.5C5-1 0-.3 0 2.5C0 5.7 7 4 7 7.5C7 10.4 1.5 11 0 8.5',
    T: 'M0 0H7M3.5 0V10', U: 'M0 0V6.4Q0 10 3.5 10T7 6.4V0', V: 'M0 0 3.5 10 7 0',
    W: 'M0 0 2 10 5 3 8 10 10 0', X: 'M0 0 7 10M0 10 7 0', Y: 'M0 0 3.5 5.5 7 0M3.5 5V10',
    Z: 'M0 0H7L0 10H7', 0: 'M3.5 0Q0 0 0 5T3.5 10T7 5T3.5 0Z', 1: 'M1 2.5 4 0V10',
    2: 'M0 3C0-1.6 7-.6 7 2.5Q7 4 5.2 5.5L0 10H7', 3: 'M0 1.5Q1 0 3.5 0Q7 0 7 2.5Q7 5 3 5Q7 5 7 7.5Q7 10 3.5 10Q1 10 0 8',
    4: 'M5.5 10V0L0 7H7', 7: 'M0 0H7L2 10', '+': 'M0 5H7M3.5 1.5V8.5',
};

export function letterPaths(text) {
    const gap = 4;
    let x = 0;
    const paths = [...text].map(letter => {
        if (!alphabet[letter]) throw Error('Missing document glyph ' + letter);
        const item = `<path transform="translate(${x})" d="${alphabet[letter]}"/>`;
        x += ({I: 0, M: 8, W: 10, L: 6}[letter] ?? 7) + gap;
        return item;
    });
    return {paths: paths.join(''), width: x - gap};
}

function lettering(text) {
    const {paths, width} = letterPaths(text);
    const scale = Math.min(2.04, 78 / (width + 2));
    return `<g transform="translate(64 100.5) scale(${scale.toFixed(3)}) translate(${-width / 2} -5)"
        fill="none" stroke="#fff" stroke-width="2.05" stroke-linecap="round" stroke-linejoin="round">${paths}</g>`;
}

const tar = {
    tgz: '#087665', tbz: '#295bb3', tb2: '#295bb3', tbz2: '#295bb3', txz: '#74409b',
    tzst: '#007285', tlz4: '#4f7a1f', taz: '#364864', cpgz: '#087665',
};

// Glyphs are drawn in a 64 by 64 box. At 16–28 px they fill the page.
function symbol(key, ink, small) {
    const fill = (d, color = ink) => `<path fill="${color}" d="${d}"/>`;
    const line = (d, color = '#fff', w = 5) =>
        `<path d="${d}" fill="none" stroke="${color}" stroke-width="${w}" stroke-linejoin="round" stroke-linecap="round"/>`;
    const rect = (x, y, w, h, r, color = ink) =>
        `<rect x="${x}" y="${y}" width="${w}" height="${h}" rx="${r}" fill="${color}"/>`;
    const dot = (x, y, r, color) => `<circle cx="${x}" cy="${y}" r="${r}" fill="${color}"/>`;
    switch (key) {
        case 'zip':
            return rect(18, 0, 28, 63, 5, '#a63b0d') +
                fill('M18 0H46V27H18Z', '#d55210') +
                line('M24 3V24M40 3V24', '#ffbc4c', 4) +
                line('M33 4H42M22 11H31M33 18H42', '#fff1be', 5) +
                fill('M19 30Q19 27 23 27H41Q45 27 45 30L51 53Q53 62 44 62H20Q11 62 13 53Z', '#752013') +
                fill('M19 26Q19 23 23 23H41Q45 23 45 26L51 51Q53 59 44 59H20Q11 59 13 51Z', 'url(#gold)') +
                rect(21, 43, 22, 10, 5, '#8e310d') + rect(27, 21, 10, 15, 3, '#9c3308') +
                rect(29, 21, 6, 12, 2, '#fff3bc');
        case 'seven':
            return rect(4, 3, 56, 58, 11) + rect(4, 3, 56, 45, 10, '#334155') +
                fill('M14 13H49V21L33 52H22L39 22H14Z', '#fff') +
                rect(40, 45, 13, 6, 3, '#ffb733');
        case 'bundle':
            return rect(1, 13, 62, 42, 8, '#b05816') + rect(1, 9, 62, 41, 7, '#ec9b3b') +
                fill('M2 28H62V38H2Z', '#c06c20') + rect(0, 25, 64, 9, 2, '#ffe2a5') +
                rect(23, 8, 18, 47, 2, ink) + rect(18, 20, 28, 20, 5, '#fff1bf') +
                rect(23, 25, 18, 10, 2, ink) + line('M31 30H40', '#ffdc6b', 3);
        case 'books':
            return ['#0c846c', '#3763b4', '#bc3754'].map((color, i) => {
                const y = 44 - i * 19;
                return rect(2, y, 60, 17, 5, color) + rect(8, y + 5, 48, 7, 2, '#fff2d6');
            }).join('') + rect(24, 4, 17, 58, 2, '#663421') + rect(19, 21, 27, 23, 5, '#ffbe3e') +
                rect(24, 26, 17, 13, 2, '#83361b') + line('M32 32H41', '#ffe478', 3);
        case 'disc':
            return dot(32, 32, 31, 'url(#disc)') + fill('M32 32 13 8Q18 3 28 2ZM32 32 51 56Q45 61 36 62Z', '#fff') +
                dot(32, 32, 14, ink) + dot(32, 32, 7.5, '#fff');
        case 'box':
            return fill('M2 16 32 1 62 16 32 31Z') + fill('M2 20 30 34V63L2 48Z') +
                fill('M34 34 62 20V48L34 63Z') +
                fill('M2 16 32 1 62 16 32 31Z', '#ffffff40') + fill('M2 20 30 34V63L2 48Z', '#ffffff22') +
                fill('M12 11 22 6 51 21 51 37 46 36 41 41 41 26Z', '#ffcb68');
        case 'drawers':
            return [5, 34].map(y => rect(3, y, 58, 26, 4) + rect(21, y + 6, 22, 7, 2, '#e1fbff')).join('');
        case 'press':
            return fill('M25 1H39V10H50L32 25 14 10H25ZM25 63H39V54H50L32 39 14 54H25Z') +
                rect(1, 28, 62, 8, 4, '#e48217');
        case 'bolt':
            return rect(3, 5, 58, 54, 15) + fill('M34 8 14 36H28L24 57 51 26H37L42 8Z', '#fff5a9');
        case 'cross':
            return rect(3, 5, 58, 54, 12) + line('M16 15 48 49M16 49 48 15', '#fff', 8) + line('M8 32H20M44 32H56', '#9cdbfc', 4);
        case 'window':
            return [3, 34].map(x => rect(x, 3, 27, 27, 2) + rect(x, 34, 27, 27, 2)).join('');
        case 'drive':
        case 'vm':
            return fill('M2 42 10 9Q11 5 16 5H48Q53 5 54 9L62 42Z', key === 'drive' ? '#9eaec1' : ink) +
                rect(0, 37, 64, 23, 7, '#293d54') + rect(7, 46, 28, 5, 2, '#e6ecf5') +
                dot(53, 48, 4, '#62edbe') + (small ? '' : key === 'drive' ? line('M32 11V28M24 21 32 29 40 21', ink, 5) :
                    line('M21 13H43V29H21Z', '#fff', 4));
        case 'grid':
            return rect(2, 4, 60, 56, 9) + line('M11 24H53M26 25V53M37 39H53', '#fff', 5);
        case 'chip':
            return line('M12 15H2M12 32H2M12 49H2M52 15H62M52 32H62M52 49H62', ink, 5) +
                rect(10, 4, 44, 56, 5) + rect(19, 15, 26, 28, 3, '#efe2b1');
        case 'mail':
        case 'mailbox':
            return rect(2, 9, 60, 46, 6) + line('M5 15 32 36 59 15', '#fff', 5) +
                (key === 'mailbox' ? rect(0, 46, 64, 13, 4, '#e9a23c') : '');
        case 'globe':
            return dot(32, 32, 31, ink) + line('M5 32H59M32 4C13 20 13 44 32 60C51 44 51 20 32 4Z');
        case 'library':
            return rect(3, 5, 14, 54, 3) + rect(21, 5, 14, 54, 3, '#4974aa') +
                fill('M37 10L50 6 63 55 49 59Z', '#d78426');
        default:
            throw Error('Unknown document pictogram ' + key);
    }
}

export function documentSvg({glyph, tint}, extension, size = 128) {
    const ink = tar[extension] || '#' + tint;
    const label = extension === 'hfsplus' ? 'HFS+' : extension.toUpperCase();
    const small = size < 32;
    const stamped = size >= 96;
    const print = label.length > 4 && size < 48 ? '' : label;
    const caption = !small && print.length > 0;
    const scale = small ? 1.24 : caption ? 0.82 : 1.08;
    const y = caption ? 51 : 69;
    const fold = 'M17 14Q17 4 27 4H87L111 28V114Q111 123 102 123H26Q17 123 17 114Z';
    return `<svg xmlns="http://www.w3.org/2000/svg" width="128" height="128" viewBox="0 0 128 128">
  <title>${label} — ArcForge</title>
  <defs>
    <linearGradient id="paper" x2="0.35" y2="1">
      <stop stop-color="#fff"/><stop offset="0.6" stop-color="#f8fafc"/><stop offset="1" stop-color="#e1e9f1"/>
    </linearGradient>
    <linearGradient id="fold" x2="1" y2="0.2">
      <stop stop-color="#b9c9d8"/><stop offset=".5" stop-color="#e3edf6"/><stop offset="1" stop-color="#ffffff"/>
    </linearGradient>
    ${glyph === 'zip' ? '<linearGradient id="gold" x2=".8" y2=".6"><stop stop-color="#ffdc61"/><stop offset="1" stop-color="#ff9900"/></linearGradient>' : ''}
    ${glyph === 'disc' ? '<linearGradient id="disc" x2=".85" y2=".65"><stop stop-color="#4985df"/><stop offset=".32" stop-color="#84dfeb"/><stop offset=".54" stop-color="#ffce91"/><stop offset=".81" stop-color="#c592e6"/><stop offset="1" stop-color="#6669a3"/></linearGradient>' : ''}
  </defs>
  <path d="${fold}" transform="translate(0 2)" fill="#11253b" opacity=".21"/>
  <path d="${fold}" fill="url(#paper)" stroke="#97a6b6" stroke-width="${small ? 4 : 1.2}" stroke-linejoin="round"/>
  <path fill="#7288a3" opacity=".21" d="M86 5 111 29V36L90 32Q84 31 85 23Z"/>
  <path d="M87 4V21Q87 28 94 28H111Z" fill="url(#fold)" stroke="#acbac9" stroke-width="1" stroke-linejoin="round"/>
  ${stamped ? '<g transform="translate(22 9) scale(.057)"><path fill="#f46a17" d="M22 197C-2 117 62 26 141 17H179C236 23 295 86 301 139Q220 104 146 157L74 140Q105 126 131 81Q88 120 68 127Q61 161 22 197Z"/><path fill="#ce4109" d="M111 192Q329 50 284 231Q195 162 111 192ZM77 213Q170 153 277 239Q252 279 218 293C166 286 141 198 77 213ZM31 239Q105 194 145 263L205 298C135 328 57 294 31 239Z"/><path fill="#ffb359" d="M22 197 73 139 119 153Q121 192 75 207L40 225Q12 231 22 197Z"/><path fill="#ffc933" d="M145 13H179L188 97H133Z"/></g>' : ''}
  <g transform="translate(64 ${y}) scale(${scale}) translate(-32 -32)">${symbol(glyph, ink, small)}</g>
  ${caption ? `<rect x="14" y="82" width="100" height="37" rx="8" fill="${ink}"/>\n  ${lettering(print)}` : ''}
</svg>
`.replace(/^ +$\n/gm, '');
}

// Alternative for a Breeze desktop. The compact monochrome square keeps
// the zipper and the pull. Larger squares also carry the format and color.
export function zippedTile({tint}, extension, size) {
    const ink = tar[extension] || '#' + tint;
    const label = extension.toUpperCase();
    if (size === 16 || size === 22) {
        const pad = (size - 16) / 2;
        return `<svg xmlns="http://www.w3.org/2000/svg" width="${size}" height="${size}" viewBox="0 0 ${size} ${size}">
  <style id="current-color-scheme">.ColorScheme-Text { color:#38424a; }</style>
  <g class="ColorScheme-Text" fill="currentColor">
    <path fill-rule="evenodd" d="M1 1H${size-1}V${size-1}H1ZM2 2V${size-2}H${size-2}V2Z"/>
    <path transform="translate(${pad} 0)" fill-rule="evenodd" d="M7 2H9V3H7ZM6 3H8V4H6ZM8 4H10V5H8ZM6 5H8V6H6ZM7 6H9L11 11H5ZM7.5 8L7 10H9L8.5 8Z"/>
  </g>
</svg>
`;
    }
    const showLabel = size >= 32;
    const s = showLabel ? 1 : 1.4;
    return `<svg xmlns="http://www.w3.org/2000/svg" width="${size}" height="${size}" viewBox="0 0 128 128">
  <defs>
    <linearGradient id="top" x1="0" x2="0.35" y1="0" y2="1">
      <stop stop-color="#fff" stop-opacity=".21"/><stop offset="1" stop-color="#fff" stop-opacity="0"/>
    </linearGradient>
  </defs>
  <rect x="8" y="12" width="112" height="112" rx="8" fill="#000" opacity=".1"/>
  <rect x="8" y="8" width="112" height="112" rx="8" fill="${ink}"/>
  <rect x="8" y="8" width="112" height="112" rx="8" fill="url(#top)"/>
  <g transform="translate(64 8) scale(${s})">
    <path fill="#14222d" opacity=".30" d="M-14 0H14V47H-14Z"/>
    <path fill="#fff" d="M-12 0H2V7H-12ZM-2 8H12V15H-2ZM-12 16H2V23H-12ZM-2 24H12V31H-2Z"/>
    <path fill="#15222a" opacity=".18" d="M-11 38H11L23 73H-23Z"/>
    <path fill="#ffd465" fill-rule="evenodd" d="M-10 34H10L21 62Q23 70 15 70H-15Q-23 70-21 62ZM-7 54Q-12 54-12 59Q-12 63-7 63H7Q12 63 12 59Q12 54 7 54Z"/>
    <rect x="-5" y="28" width="10" height="17" rx="4" fill="#fff2b1"/>
  </g>
  ${showLabel ? lettering(label) : ''}
</svg>
`;
}
