// An independent drawing of the front-facing Windows compressed folder.
// Keep the proportions and horizontal closure. Use the approved ArcForge
// vector paths directly, so the two pangolin editions cannot drift apart.
import {readFileSync} from 'node:fs';
import {letterPaths} from './documents.mjs';

export const folderResource = document => Number(document) + 100;

function curlSource(name) {
    const svg = readFileSync(new URL('../../assets/brand/arcforge-' + name + '.svg', import.meta.url), 'utf8');
    return svg.slice(svg.indexOf('<path'), svg.lastIndexOf('</svg>')).trim();
}

const curl = curlSource('flat');
const compact = curlSource('small');

function enamel(size) {
    const drawing = size < 48 ? compact : curl;
    const mark = drawing.replace('#f66b0e', 'url(#amber)').replace('#ffda37', 'url(#pull)');
    const shadow = size < 36 ? '' : `<g fill="#7e3308" opacity=".24" transform="translate(0 11)">${drawing.replaceAll(/ fill="#[0-9a-f]{6}"/g, '')}</g>`;
    const transform = size < 32 ? 'translate(78 29) scale(.121)' : 'translate(79 33) scale(.106)';
    return `<g id="curl" transform="${transform}">${shadow}${mark}</g>`;
}

function teeth(size) {
    if (size < 32) {
        const count = Math.floor(size * .36);
        const pitch = 98 / count;
        return `<path d="M6 68H122V80H6Z" fill="#795734"/>
            <path d="M23 70H122V74H23Z" fill="#efe9e1"/>
            ${Array.from({length: count}, (_, i) =>
                `<rect x="${(23 + i * pitch).toFixed(2)}" y="69" width="${(pitch * .5).toFixed(2)}" height="10" fill="#d0cccc"/>`).join('')}`;
    }
    const pairs = Math.min(20, Math.floor(size * .28));
    const pitch = 100 / pairs;
    const width = (pitch * .5).toFixed(3);
    const pins = Array.from({length: 2 * pairs}, (_, i) =>
        `<rect x="${(22 + i * pitch / 2).toFixed(3)}" y="${i % 2 ? 68.5 : 72}" width="${width}" height="6.3" rx=".7" fill="url(#pin)" stroke="#755536" stroke-opacity=".62" stroke-width=".34"/>`);
    return `<path fill="url(#seam)" d="M6 68H122V79H6Z"/>
        <path stroke="#e7d8c6" stroke-width="2.6" d="M22 73.5H122"/>
        ${pins.join('')}`;
}

function lettering(label, tint, size) {
    if (size < 32 || (size < 44 && label.length > 4)) return '';
    const {paths, width} = letterPaths(label);
    const scale = Math.min(size < 48 ? 1.5 : 1.22, 72 / (width + 2));
    const x = 113 - width * scale;
    return `<g id="format" transform="translate(${x.toFixed(2)} 94) scale(${scale.toFixed(3)}) translate(0 -5)"
        fill="none" stroke="${tint}" stroke-width="${size < 48 ? 2.45 : 2.22}" stroke-linecap="round" stroke-linejoin="round">${paths}</g>`;
}

export function folderSvg({tint}, extension, size = 128) {
    const label = extension === 'hfsplus' ? 'HFS+' : extension.toUpperCase();
    const ink = extension === 'zip' ? '#743800' : '#' + tint;
    const front = 'M6 45Q6 38 13 38H42C50 38 50 30 58 30H115Q122 30 122 37V103Q122 110 115 110H13Q6 110 6 103Z';
    const back = 'M6 50V25Q6 18 13 18H42C50 18 51 29 57 29H115Q122 29 122 36V50Z';
    const slider = 'M6 70Q6 66 10 66H18L24 69V77L18 81H10Q6 81 6 77Z';
    return `<svg xmlns="http://www.w3.org/2000/svg" width="128" height="128" viewBox="0 0 128 128">
  <title>${label} — ArcForge</title>
  <defs>
    <linearGradient id="back" x2=".4" y2="1">
      <stop stop-color="#ffce2c"/><stop offset=".48" stop-color="#ffb608"/><stop offset="1" stop-color="#ec9300"/>
    </linearGradient>
    <linearGradient id="face" x2=".43" y2="1">
      <stop stop-color="#ffeda8"/><stop offset=".43" stop-color="#ffdf78"/><stop offset=".93" stop-color="#ffd14a"/><stop offset="1" stop-color="#ffc536"/>
    </linearGradient>
    <linearGradient id="edge" x2="0" y2="1">
      <stop stop-color="#ffdc74"/><stop offset=".68" stop-color="#ffd55c"/><stop offset="1" stop-color="#e79a09"/>
    </linearGradient>
    <linearGradient id="amber" x2=".5" y2="1">
      <stop stop-color="#ffa414"/><stop offset=".55" stop-color="#ff710a"/><stop offset="1" stop-color="#df4800"/>
    </linearGradient>
    <linearGradient id="pull" x2=".1" y2="1">
      <stop stop-color="#fff28c"/><stop offset="1" stop-color="#ffbc0a"/>
    </linearGradient>
    <linearGradient id="seam" x2="0" y2="1">
      <stop stop-color="#b07c33"/><stop offset=".49" stop-color="#503a23"/><stop offset="1" stop-color="#986125"/>
    </linearGradient>
    <linearGradient id="pin" x2="0" y2="1">
      <stop stop-color="#ffffff"/><stop offset=".32" stop-color="#e5e3df"/><stop offset=".8" stop-color="#adaba6"/><stop offset="1" stop-color="#807972"/>
    </linearGradient>
    <linearGradient id="silver" x2=".4" y2="1">
      <stop stop-color="#fff"/><stop offset=".4" stop-color="#dcdad6"/><stop offset=".82" stop-color="#b5b3af"/><stop offset="1" stop-color="#a19c94"/>
    </linearGradient>
  </defs>
  <path d="${back}" fill="url(#back)" stroke="#edaa16" stroke-width=".65"/>
  <path d="${front}" fill="#683d04" opacity=".18" transform="translate(0 2)"/>
  <path d="${front}" fill="url(#face)" stroke="url(#edge)" stroke-width="1.3"/>
  <path d="M7 46Q7 39 13 39H42C50 39 50 31 58 31H115Q121 31 121 37" stroke="#fff5ce" opacity=".89" stroke-width="1.5" fill="none"/>
  ${enamel(size)}
  <g id="zipper">
    ${teeth(size)}
    <path d="${slider}" fill="#764713" opacity=".24" transform="translate(.6 1.5)"/>
    <path d="${slider}" fill="url(#silver)" stroke="#988979" stroke-width=".6"/>
    <rect x="10.5" y="72" width="10.6" height="33" rx="1.8" fill="#864817" opacity=".24"/>
    <path fill-rule="evenodd" d="M10 73Q10 71 12 71H18Q20 71 20 73V102Q20 104 18 104H12Q10 104 10 102ZM12 95V102H18V95Z"
          fill="url(#silver)" stroke="#9e9285" stroke-width=".7"/>
    <rect x="10" y="71" width="10" height="4.3" rx="1.2" fill="url(#pin)" stroke="#998779" stroke-width=".6"/>
    <rect x="12.4" y="95.5" width="5.2" height="5.7" rx=".6" fill="${size < 32 ? ink : '#ffda61'}"/>
  </g>
  ${lettering(label, ink, size)}
</svg>
`;
}
