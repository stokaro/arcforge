// Run with node --test scripts/icons/linux-themes.test.mjs.
import assert from 'node:assert/strict';
import {execFileSync} from 'node:child_process';
import {mkdtempSync, readFileSync, readdirSync, rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import test from 'node:test';
import {fileURLToPath} from 'node:url';

const generator = fileURLToPath(new URL('../generate_app_icons.mjs', import.meta.url));
const brand = fileURLToPath(new URL('../../assets/brand/', import.meta.url));

test('opt-in Linux themes cover the package aliases without replacing system themes', t => {
    const out = mkdtempSync(join(tmpdir(), 'arcforge-themes-'));
    t.after(() => rmSync(out, {recursive: true, force: true}));
    execFileSync(process.execPath, [generator, '--linux-themes', out]);
    const types = readFileSync(join(brand, 'linux-document-types.txt'), 'utf8').trim().split(/\r?\n/);
    const names = ['ArcForge-Adwaita', 'ArcForge-Breeze', 'ArcForge-Breeze-Zip'];
    assert.deepEqual(readdirSync(out).filter(f => f !== 'README.txt').sort(), names);
    for (const name of names) {
        const root = join(out, name);
        const square = name.endsWith('-Zip');
        const index = readFileSync(join(root, 'index.theme'), 'utf8').split('\n');
        assert(index.includes(`Inherits=${name.endsWith('Adwaita') ? 'Adwaita' : 'breeze'},hicolor`));
        const dirs = index.find(s => s.startsWith('Directories=')).split('=')[1].split(',');
        assert.equal(dirs.length, 7);
        for (const size of [16, 22, 24, 32, 48, 64, 'scalable']) {
            const dir = (size === 'scalable' ? size : `${size}x${size}`) + '/mimetypes';
            assert(dirs.includes(dir) && index.includes(`[${dir}]`));
            for (const row of types) {
                const [ext, mime] = row.split(' ');
                const kind = square || size === 'scalable' ? '.svg' : '.png';
                const file = join(root, dir, mime.replace('/', '-') + kind);
                const bytes = readFileSync(file);
                if (square) {
                    const svg = bytes.toString();
                    assert.equal(svg.includes('currentColor'), size === 16 || size === 22);
                    assert.equal(svg.includes('<text'), false);
                } else {
                    const original = ext + (size === 'scalable' ? '.svg' : `-${size}.png`);
                    assert.deepEqual(bytes, readFileSync(join(brand, 'hicolor', original)));
                }
            }
        }
    }
});
