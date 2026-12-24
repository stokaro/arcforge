// Make the ASAR fixtures with the program of the Electron project, and record
// what its reader finds in them.
//
//     node make_fixtures.mjs MODULES OUT
//
// MODULES is a folder where these were installed with npm:
//     @electron/asar@4.3.4 asar-3.2@npm:asar@3.2.0 asar-3.0@npm:asar@3.0.3
// Version 3.0 writes no checksums, and it lists folders below a link to a folder.
// Version 3.2 adds the checksum of an empty block to a file whose size is a
// multiple of a block.

import crypto from 'node:crypto';
import fs from 'node:fs';
import { createRequire } from 'node:module';
import path from 'node:path';

const [modules, out] = process.argv.slice(2).map((name) => path.resolve(name));
const load = (name) => createRequire(path.join(modules, 'x.js'))(name);
const current = load('@electron/asar');

const work = fs.mkdtempSync(path.join(out, 'work-'));
const app = path.join(work, 'app');
const put = (name, data, mode = 0o644) => {
  const file = path.join(app, name);
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.writeFileSync(file, data);
  fs.chmodSync(file, mode);
};
const lines = (count) =>
  Array.from({ length: count }, (_, line) => `line ${line} of the test\n`).join('');

put('package.json', '{"name":"fixture","version":"1.0.0","main":"main.js"}\n');
put('main.js', "require('./lib/greet').greet();\n");
put('lib/greet.js', "exports.greet = () => console.log('Hello');\n");
put('lib/copy-of-greet.js', "exports.greet = () => console.log('Hello');\n");
put('lib/deep/er/lines.txt', lines(300));
put('lib/empty.txt', '');
put('bin/run.sh', '#!/bin/sh\necho Hello\n', 0o755);
put('Привет/naïve 文件.txt', 'Привет\n');
put('native/addon.node', lines(40), 0o755);
put('native/data.bin', Buffer.from(Array.from({ length: 512 }, (_, i) => i % 251)));
fs.mkdirSync(path.join(app, 'empty folder'));
fs.symlinkSync('greet.js', path.join(app, 'lib/greeting.js'));
fs.symlinkSync('../../greet.js', path.join(app, 'lib/deep/er/up.js'));
fs.symlinkSync('lib/deep', path.join(app, 'shortcut'));

const made = [
  ['app.asar', current, {}],
  ['unpacked.asar', current, { unpackDir: 'native' }],
  ['v3.2.asar', load('asar-3.2'), {}],
  ['v3.0.asar', load('asar-3.0'), {}],
];
const record = [];
for (const [name, asar, options] of made) {
  const file = path.join(out, name);
  fs.rmSync(`${file}.unpacked`, { recursive: true, force: true });
  await asar.createPackageWithOptions(app, file, options);
  const hash = (data) => crypto.createHash('sha256').update(data).digest('hex');
  record.push(`file ${name} ${hash(fs.readFileSync(file))}`);
  const links = [];
  for (const listed of current.listPackage(file, { isPack: false })) {
    const entry = listed.slice(1);
    // Electron looks for them where the link leads to.
    if (links.some((link) => entry.startsWith(`${link}/`))) continue;
    const found = current.statFile(file, entry, false);
    if ('link' in found) {
      links.push(entry);
      record.push(`link ${name} ${entry}`, `target ${name} ${found.link}`);
    } else if ('files' in found) {
      record.push(`folder ${name} ${entry}`);
    } else {
      const data = current.extractFile(file, entry, false);
      record.push(`entry ${name} ${data.length} ${hash(data)} ${entry}`);
    }
  }
}
fs.rmSync(work, { recursive: true });
const head = [
  '# ASAR archives of a small app. research/asar/make_fixtures.mjs made them and this list.',
  '# app.asar and unpacked.asar: written by @electron/asar 4.3.4. v3.2.asar, v3.0.asar: by asar 3.2.0 and 3.0.3.',
  '# @electron/asar 4.3.4 read all of them.',
];
fs.writeFileSync(path.join(out, 'manifest.txt'), [...head, ...record, ''].join('\n'));
