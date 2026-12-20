// File-manager artwork is optional. No installer changes the desktop theme.
// These exports live under the kit, never in the user's icon search path.
import {mkdirSync, readFileSync, writeFileSync} from 'node:fs';
import {join} from 'node:path';
import {zippedTile} from './documents.mjs';

const readme = `ArcForge archive icons for GNOME and KDE Plasma

Choose one theme:

ArcForge-Adwaita     ArcForge documents with Adwaita for everything else
ArcForge-Breeze      The same documents with Breeze for everything else
ArcForge-Breeze-Zip  An alternate square archive with a gold zipper for Breeze

Each theme contains only the archive MIME icons. Make sure its parent
theme is installed. Copy the chosen folder to ~/.local/share/icons/
(or $XDG_DATA_HOME/icons/). Select it under Icons in GNOME Tweaks or
Plasma System Settings. Reopen Files or Dolphin. To undo, select your
previous icon theme and remove only the folder you copied.

This changes the look of these file types throughout that user's desktop,
regardless of which application opens them. It does not change the default
application, replace system artwork or affect other users.
`;

export function linuxThemes(out, brand, documents) {
    const aliases = readFileSync(join(brand, 'linux-document-types.txt'), 'utf8')
        .trim().split(/\r?\n/).map(line => line.split(' '));
    for (const [theme, parent, square] of [
        ['ArcForge-Adwaita', 'Adwaita', false],
        ['ArcForge-Breeze', 'breeze', false],
        ['ArcForge-Breeze-Zip', 'breeze', true],
    ]) {
        const root = join(out, theme);
        const directories = [];
        const sections = [];
        for (const size of [16, 22, 24, 32, 48, 64, 128]) {
            const scalable = size === 128;
            const dir = (scalable ? 'scalable' : `${size}x${size}`) + '/mimetypes';
            const folder = join(root, dir);
            mkdirSync(folder, {recursive: true});
            directories.push(dir);
            sections.push(`[${dir}]`, 'Context=MimeTypes', `Size=${size}`,
                ...(scalable ? ['Type=Scalable', 'MinSize=65', 'MaxSize=512'] : ['Type=Fixed']), '');
            for (const [ext, mime] of aliases) {
                const name = mime.replace('/', '-') + (square || scalable ? '.svg' : '.png');
                const art = square ? zippedTile(documents.get(ext), ext, size)
                    : readFileSync(join(brand, 'hicolor', ext + (scalable ? '.svg' : `-${size}.png`)));
                writeFileSync(join(folder, name), art);
            }
        }
        const index = ['[Icon Theme]', `Name=${theme.replaceAll('-', ' ')}`,
            'Comment=ArcForge archive files', `Inherits=${parent},hicolor`,
            ...(square ? ['FollowsColorScheme=true'] : []),
            `Directories=${directories.join(',')}`, '', ...sections];
        writeFileSync(join(root, 'index.theme'), index.join('\n'));
    }
    writeFileSync(join(out, 'README.txt'), readme);
}
