import assert from 'node:assert/strict';
import {readFileSync} from 'node:fs';
import {test} from 'node:test';
import {folderSvg, folderResource} from './windows-folders.mjs';

const read = file => readFileSync(new URL('../../assets/brand/' + file, import.meta.url), 'utf8');
const groups = read('documents.txt').trim().split(/\r?\n/).filter(line => !line.startsWith('#'))
    .map(row => row.split(/\s+/));
const formats = groups.flatMap(([, , , tint, ...extensions]) => extensions.map(ext => ({tint, ext})));

test('each Windows class keeps its document and gets a separate folder resource', () => {
    const ids = new Set([1, ...groups.map(([resource]) => Number(resource))]);
    for (const [resource] of groups) {
        const id = folderResource(resource);
        assert.equal(id, Number(resource) + 100);
        assert.ok(id < 65536 && !ids.has(id));
        ids.add(id);
    }
});

test('each suffix has a vector zipped folder in every Explorer size', () => {
    for (const {tint, ext} of formats) {
        const label = ext === 'hfsplus' ? 'HFS+' : ext.toUpperCase();
        for (const size of [16,20,24,28,30,32,36,40,44,48,60,64,72,80,96,128,256]) {
            const svg = folderSvg({tint}, ext, size);
            assert.ok(svg.includes('<title>' + label + ' — ArcForge</title>'), ext);
            assert.match(svg, /id="curl"/);
            assert.match(svg, /id="zipper"/);
            assert.doesNotMatch(svg, /<image|<text|href="(?!#)|undefined|NaN|Infinity/);
            if (size >= 64) assert.match(svg, /id="format"/);
            if (size < 32) assert.doesNotMatch(svg, /id="format"/);
        }
    }
});

test('folder name and color still distinguish common archive formats', () => {
    const unique = new Set();
    for (const {tint, ext} of formats) {
        const svg = folderSvg({tint}, ext, 128).replace(/<title>.*<\/title>/, '');
        assert.ok(!unique.has(svg), ext);
        unique.add(svg);
    }
});
