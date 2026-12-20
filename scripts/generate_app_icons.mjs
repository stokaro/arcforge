#!/usr/bin/env node
// Build native containers from the reviewed PNG layers and hand-drawn SVGs.
// No network, fonts or third-party JS packages are needed.
import {execFileSync} from 'node:child_process';
import {cpSync, copyFileSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {dirname, join, resolve} from 'node:path';
import {fileURLToPath} from 'node:url';
import {parseArgs} from 'node:util';
import {documentSvg} from './icons/documents.mjs';
import {linuxThemes} from './icons/linux-themes.mjs';
import {folderSvg, folderResource} from './icons/windows-folders.mjs';

const {values} = parseArgs({options: {
    'llvm-rc': {type: 'string', default: 'llvm-rc'},
    'unpacker-only': {type: 'boolean'},
    'platform': {type: 'string', default: 'all'},
    'kit': {type: 'string'},
    'linux-themes': {type: 'string'},
    'windows-folders': {type: 'string'},
}});
const target = values['unpacker-only'] ? 'macos' : values.platform;
if (!['all', 'macos', 'linux', 'windows', 'web'].includes(target)) throw Error('Unknown platform ' + target);
const include = name => target === 'all' || target === name;
const brand = resolve(dirname(fileURLToPath(import.meta.url)), '../assets/brand');
const kit = values.kit && resolve(values.kit);
const sizes = [16, 20, 24, 28, 30, 32, 36, 40, 44, 48, 60, 64, 72, 80, 96, 128, 256];
const linuxSizes = [16, 22, 24, 32, 48, 64, 96, 128, 256, 512];
const text = name => readFileSync(join(brand, name), 'utf8');
const documents = new Map();
const groups = [];
for (const row of text('documents.txt').trim().split(/\r?\n/)) {
    if (row.startsWith('#')) continue;
    const [resource, id, glyph, tint, ...extensions] = row.split(/\s+/);
    const group = {resource, id, glyph, tint, primary: extensions[0]};
    groups.push(group);
    for (const ext of extensions) {
        if (documents.has(ext)) throw Error('Duplicate extension ' + ext);
        documents.set(ext, group);
    }
}
const temp = mkdtempSync(join(tmpdir(), 'arcforge-icons-'));

function save(path, data) {
    mkdirSync(dirname(path), {recursive: true});
    writeFileSync(path, data);
}

function vector(ext, px) {
    return documentSvg(documents.get(ext), ext, px);
}

function png(svg, size) {
    return execFileSync('rsvg-convert', ['-w', String(size), '-h', String(size)], {
        input: svg, maxBuffer: 32 * 1024 * 1024,
    });
}

function iconDirectory(render, pixels = sizes) {
    const header = Buffer.alloc(6 + 16 * pixels.length);
    header.writeUInt16LE(1, 2);
    header.writeUInt16LE(pixels.length, 4);
    let offset = header.length;
    const images = pixels.map((size, index) => {
        const image = render(size);
        const row = 6 + 16 * index;
        header[row] = header[row + 1] = size === 256 ? 0 : size;
        header.writeUInt16LE(1, row + 4);
        header.writeUInt16LE(32, row + 6);
        header.writeUInt32LE(image.length, row + 8);
        header.writeUInt32LE(offset, row + 12);
        offset += image.length;
        return image;
    });
    return Buffer.concat([header, ...images]);
}

function icns(path, render) {
    const dir = join(temp, 'render.iconset');
    mkdirSync(dir, {recursive: true});
    // A 16 pt retina slot is still used at 16 pt. Keep its silhouette simple.
    for (const pt of [16, 32, 128, 256, 512]) {
        for (const scale of [1, 2]) {
            const suffix = scale === 2 ? '@2x' : '';
            save(join(dir, `icon_${pt}x${pt}${suffix}.png`), render(pt * scale, pt));
        }
    }
    mkdirSync(dirname(path), {recursive: true});
    execFileSync('iconutil', ['-c', 'icns', dir, '-o', path]);
}

function apple(name, out) {
    const compiled = join(temp, name);
    mkdirSync(compiled);
    const source = join(brand, 'macos', name + '.icon');
    execFileSync('xcrun', ['actool', source, '--compile', compiled, '--platform', 'macosx',
        '--minimum-deployment-target', '13.0', '--app-icon', name,
        '--output-partial-info-plist', join(temp, name + '.plist')], {stdio: 'inherit'});
    mkdirSync(out, {recursive: true});
    copyFileSync(join(compiled, 'Assets.car'), join(out, 'Assets.car'));
    const developer = execFileSync('xcode-select', ['-p'], {encoding: 'utf8'}).trim();
    const tool = join(developer, '../Applications/Icon Composer.app/Contents/Executables/ictool');
    const file = join(temp, name + '.png');
    execFileSync(tool, [source, '--export-image', '--output-file', file, '--platform', 'macOS',
        '--rendition', 'Default', '--width', '1024', '--height', '1024', '--scale', '1',
        '--design-generation', '26']);
    // The catalog owns padding on macOS 26+. Classic ICNS needs the optical
    // inset baked into the canvas so the tile lines up with its neighbors.
    const asset = readFileSync(file).toString('base64');
    const tile = `<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="1024" height="1024">
        <image x="100" y="100" width="824" height="824" xlink:href="data:image/png;base64,${asset}"/></svg>`;
    icns(join(out, name + '.icns'), size => png(tile, size));
    if (kit) {
        copyFileSync(file, join(kit, name + '-macOS.png'));
        copyFileSync(join(out, name + '.icns'), join(kit, name + '.icns'));
    }
}

const app = size => png(text(size < 32 ? 'arcforge-small.svg' : 'arcforge.svg'), size);
const fileIcon = (ext, size, pt = size) => png(vector(ext, pt), size);
function macos() {
    apple('ArcForgeUnpackerFree', join(brand, 'unpacker'));
    if (values['unpacker-only']) return;
    apple('ArcForge', brand);
    const names = new Set(text('mac-document-types.txt').trim().split(/\r?\n/).map(line => line.split(' ')[0]));
    for (const ext of names) {
        const path = join(brand, 'documents', 'ArcForge-' + ext.toUpperCase() + '.icns');
        icns(path, (px, pt) => fileIcon(ext, px, pt));
    }
}

function windows() {
    const primary = iconDirectory(app);
    save(join(brand, 'ArcForge.ico'), primary);
    save(join(temp, 'ArcForge.ico'), primary);
    const resources = ['1 ICON "ArcForge.ico"'];
    for (const {resource, primary: ext} of groups) {
        const file = resource + '.ico';
        save(join(temp, file), iconDirectory(px => fileIcon(ext, px)));
        resources.push(`${resource} ICON "${file}"`);
    }
    // Append the second family so existing group IDs and image order stay stable.
    for (const group of groups) {
        const id = folderResource(group.resource);
        const file = id + '.ico';
        save(join(temp, file), iconDirectory(px => png(folderSvg(group, group.primary, px), px)));
        resources.push(`${id} ICON "${file}"`);
    }
    save(join(temp, 'arcforge.rc'), resources.join('\n') + '\n');
    execFileSync(values['llvm-rc'], ['/fo', 'arcforge.res', 'arcforge.rc'], {cwd: temp});
    copyFileSync(join(temp, 'arcforge.res'), join(brand, 'arcforge.res'));
}

function windowsGallery(root, documentFolder) {
    const planes = [...sizes, 512, 1024];
    const assets = (dir, ext) => ({
        png: Object.fromEntries(planes.map(px => [px, dir + '/' + ext + '/' + px + '.png'])),
        svg: dir + '/' + ext + '/' + ext + '.svg',
        ico: dir + '/' + ext + '/' + ext + '.ico',
    });
    const library = Array.from(documents, ([ext, group]) => [ext, {
        primary: group.primary,
        folders: assets('Formats', ext),
        documents: assets(documentFolder, ext),
    }]);
    const template = readFileSync(new URL('./icons/windows-folders.html', import.meta.url), 'utf8');
    save(join(root, 'index.html'), template.replace('__CATALOG__', JSON.stringify(library))
        .replace('__SIZES__', JSON.stringify(planes)));
}

function windowsFolders(root) {
    for (const [ext, group] of documents) {
        const dir = join(root, ext);
        const render = px => png(folderSvg(group, ext, px), px);
        save(join(dir, ext + '.svg'), folderSvg(group, ext));
        save(join(dir, ext + '-small.svg'), folderSvg(group, ext, 16));
        save(join(dir, ext + '-compact.svg'), folderSvg(group, ext, 32));
        save(join(dir, ext + '.ico'), iconDirectory(render));
        for (const px of [...sizes, 512, 1024]) save(join(dir, px + '.png'), render(px));
    }
}

function linux() {
    const dir = join(brand, 'hicolor');
    for (const size of linuxSizes) {
        save(join(dir, size + '.png'), app(size));
    }
    const aliases = text('linux-document-types.txt').trim().split(/\r?\n/);
    for (const ext of new Set(aliases.map(row => row.split(' ')[0]))) {
        save(join(dir, ext + '.svg'), vector(ext, 128));
        for (const size of [16, 22, 24, 32, 48, 64]) {
            save(join(dir, `${ext}-${size}.png`), fileIcon(ext, size));
        }
    }
}

function web() {
    const dir = join(brand, 'web');
    const favicon = size => png(text(size < 32 ? 'arcforge-small.svg' : 'arcforge-flat.svg'), size);
    save(join(dir, 'favicon.svg'), text('arcforge-small.svg'));
    save(join(dir, 'favicon.ico'), iconDirectory(favicon, [16, 24, 32, 48, 64]));
    for (const size of [16, 32, 48, 180, 192, 512]) save(join(dir, `favicon-${size}.png`), favicon(size));
}

// Optional source and export kit for design review. Only the files the app or
// the OS consumes are checked in. Keep large export sets outside the repo.
function exportKit() {
    for (const [source, dest] of [
        ['ArcForge.ico', 'ArcForge.ico'],
        ['web', 'Web'], ['hicolor', 'Linux'], ['documents.txt', 'Formats.txt'],
    ]) cpSync(join(brand, source), join(kit, dest), {recursive: true});
    for (const name of ['ArcForge', 'ArcForgeUnpackerFree']) {
        const bundle = 'macos/' + name + '.icon';
        const dir = join(kit, 'macOS', name + '.icon');
        const manifest = text(bundle + '/icon.json');
        save(join(dir, 'icon.json'), manifest);
        for (const group of JSON.parse(manifest).groups) {
            for (const layer of group.layers) {
                const file = layer['image-name'];
                save(join(dir, 'Assets', file), readFileSync(join(brand, bundle, 'Assets', file)));
            }
        }
    }
    linuxThemes(join(kit, 'Linux', 'Themes'), brand, documents);
    windowsFolders(join(kit, 'Windows', 'Formats'));
    windowsGallery(join(kit, 'Windows'), '../Documents');
    const template = readFileSync(new URL('./icons/gallery.html', import.meta.url), 'utf8');
    save(join(kit, 'index.html'), template.replace('__EXTENSIONS__', JSON.stringify([...documents.keys()])));
    apple('ArcForge', join(kit, 'macOS/ArcForge'));
    apple('ArcForgeUnpackerFree', join(kit, 'macOS/Unpacker'));

    for (const [name, stem] of [
        ['B-Relief', 'arcforge'], ['C-Flat', 'arcforge-flat'],
        ['D-Symbolic', 'arcforge-symbolic'], ['Small', 'arcforge-small'],
    ]) {
        const dir = join(kit, 'Application', name);
        const svg = text(stem + '.svg');
        save(join(dir, name + '.svg'), svg);
        const render = size => png(svg, size);
        for (const px of [...sizes, 512, 1024, 2048]) save(join(dir, px + '.png'), render(px));
        save(join(dir, name + '.ico'), iconDirectory(render));
        icns(join(dir, name + '.icns'), render);
    }
    for (const [name, src] of [['A-Pangolin', 'ArcForge.icon/Assets/Pangolin.png'],
        ['A-Unpacker', 'ArcForgeUnpackerFree.icon/Assets/Awake.png']]) {
        const dir = join(kit, 'Application', name);
        const artwork = readFileSync(join(brand, 'macos', src));
        save(join(dir, name + '.png'), artwork);
        const layer = `<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="1024" height="1024"><image width="1024" height="1024" xlink:href="data:image/png;base64,${artwork.toString('base64')}"/></svg>`;
        const render = size => png(layer, size);
        for (const px of [...sizes, 512, 1024]) save(join(dir, px + '.png'), render(px));
        save(join(dir, name + '.ico'), iconDirectory(render));
    }
    for (const ext of documents.keys()) {
        const dir = join(kit, 'Documents', ext);
        const render = (size, pt) => fileIcon(ext, size, pt);
        save(join(dir, ext + '.svg'), vector(ext, 128));
        save(join(dir, ext + '-medium.svg'), vector(ext, 48));
        save(join(dir, ext + '-compact.svg'), vector(ext, 32));
        save(join(dir, ext + '-small.svg'), vector(ext, 16));
        for (const px of [...sizes, 512, 1024]) save(join(dir, px + '.png'), render(px));
        save(join(dir, ext + '.ico'), iconDirectory(render));
        icns(join(dir, ext + '.icns'), render);
    }
}
try {
    if (values['windows-folders']) {
        const root = resolve(values['windows-folders']);
        windowsFolders(join(root, 'Formats'));
        for (const ext of documents.keys()) {
            const dir = join(root, 'Documents', ext);
            save(join(dir, ext + '.svg'), vector(ext, 128));
            save(join(dir, ext + '.ico'), iconDirectory(px => fileIcon(ext, px)));
            for (const px of [...sizes, 512, 1024]) save(join(dir, px + '.png'), fileIcon(ext, px));
        }
        windowsGallery(root, 'Documents');
    } else if (values['linux-themes']) {
        linuxThemes(resolve(values['linux-themes']), brand, documents);
    } else if (kit) {
        mkdirSync(kit, {recursive: true});
        exportKit();
    } else {
        if (include('macos')) macos();
        if (include('windows')) windows();
        if (include('linux')) linux();
        if (include('web')) web();
        if (include('windows') || include('linux')) save(join(brand, 'arcforge.png'), app(256));
    }
} finally {
    rmSync(temp, {recursive: true, force: true});
}
