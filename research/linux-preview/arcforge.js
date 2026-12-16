// Linux preview study. Load only in an isolated Sushi 51 session.
import Adw from 'gi://Adw';
import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import GObject from 'gi://GObject';
import Gtk from 'gi://Gtk';
import Pango from 'gi://Pango';

import {Renderer} from 'resource://org/gnome/NautilusPreviewer/plugin-api-1.js';

// A direct contentTypes mapping also claims ZIP subtypes (including JAR).
// Let existing registrations win and answer only for ZIP itself.
export function supportsContentType(type) {
    return type === 'application/zip';
}

const helper = Gio.File.new_for_uri(import.meta.url).get_parent().get_child('linux_archive_preview');
const maxBytes = 1 << 20;
const Item = GObject.registerClass(class ArcForgeItem extends GObject.Object {});

function notice(title, description, icon = 'dialog-information-symbolic') {
    // Sushi can start at 340 × 294. Keep the reason visible below the title.
    return new Adw.StatusPage({title, description, icon_name: icon, css_classes: ['compact']});
}

function failure(reason) {
    switch (reason?.kind) {
    case 'limit':
        return 'The archive exceeds the preview limit.';
    case 'password_required':
        return 'The index requires a password.';
    case 'volumes_unavailable':
        return 'This archive needs other files.';
    case 'source_changed':
        return 'The file changed. Close the preview and open it again.';
    case 'corrupt':
        return 'The archive index is damaged.';
    case 'unsupported':
        return 'Only a local ZIP file can be listed here.';
    default:
        return 'The archive index could not be read.';
    }
}

function cellText(row, field) {
    switch (field) {
    case 'entry':
        return row.entry === null ? '—' : '#' + (row.entry + 1);
    case 'size':
        return row.size === null ? '—' : row.size + ' B';
    case 'modified':
        return row.modified ?? '—';
    case 'kind':
        if (row.unstructured)
            return 'Invalid path';
        if (row.encrypted)
            return 'Encrypted file';
        return {directory: 'Folder', file: 'File', symlink: 'Link', special: 'Other'}[row.kind];
    default:
        return row.label;
    }
}

function column(title, field) {
    const name = field === 'label';
    const factory = new Gtk.SignalListItemFactory();
    factory.connect('setup', (_, item) => {
        const label = new Gtk.Label({
            xalign: field === 'size' || field === 'entry' ? 1 : 0,
            ellipsize: name ? Pango.EllipsizeMode.MIDDLE : Pango.EllipsizeMode.END,
            margin_top: 5, margin_bottom: 5, hexpand: true,
        });
        if (name) {
            const box = new Gtk.Box({spacing: 8});
            box.append(new Gtk.Image());
            box.append(label);
            item.child = new Gtk.TreeExpander({child: box});
        } else {
            item.child = label;
        }
    });
    factory.connect('bind', (_, item) => {
        const row = item.item.get_item().data;
        let label = item.child;
        if (name) {
            item.child.list_row = item.item;
            const box = item.child.child;
            box.get_first_child().icon_name = row.kind === 'directory'
                ? 'folder-symbolic' : 'text-x-generic-symbolic';
            label = box.get_last_child();
        }
        label.label = cellText(row, field);
        label.tooltip_text = label.label;
    });
    if (name)
        factory.connect('unbind', (_, item) => item.child.list_row = null);
    const result = Gtk.ColumnViewColumn.new(title, factory);
    result.expand = name;
    result.resizable = true;
    if (!name)
        result.fixed_width = {entry: 56, size: 84, kind: 112, modified: 168}[field];
    return result;
}

function contents(reply, actions) {
    if (reply.state.kind === 'unavailable')
        return notice('Preview unavailable', failure(reply.state.reason));
    if (reply.state.kind === 'empty')
        return notice('Empty archive', 'This ZIP contains no entries.', 'folder-symbolic');
    if (!['complete', 'partial'].includes(reply.state.kind) || reply.rows.length > 512)
        throw new Error('Invalid model');

    const box = new Gtk.Box({orientation: Gtk.Orientation.VERTICAL, spacing: 10,
        margin_start: 16, margin_end: 16, margin_top: 10, margin_bottom: 20});
    const bar = new Gtk.Box({spacing: 12});
    const count = new Gtk.Label({hexpand: true, xalign: 0, css_classes: ['heading']});
    const toggle = new Gtk.CheckButton({label: 'Show hidden', visible: reply.loaded !== reply.visible});
    bar.append(count);
    bar.append(toggle);
    box.append(bar);

    const list = new Gtk.ColumnView({show_column_separators: true});
    for (const [title, key] of [['Name', 'label'], ['Entry', 'entry'], ['Kind', 'kind'],
        ['Size', 'size'], ['Modified', 'modified']])
        list.append_column(column(title, key));
    box.append(new Gtk.ScrolledWindow({child: list, vexpand: true, has_frame: true}));
    box.append(new Gtk.Label({label: 'Metadata only · File contents were not checked',
        css_classes: ['dim-label', 'caption'], margin_end: 130, margin_top: 7, wrap: true, xalign: 0}));

    // The parent index identifies a folder. A label never identifies a record.
    // Show the ordinal separately. Names can themselves end with a number.
    const items = reply.rows.map((row, index) => {
        const item = new Item();
        item.data = row;
        item.index = index;
        return item;
    });

    // The host gives the floating toolbar its child's alignment. Keep the
    // action at the end of the footer so the content remains interactive.
    const all = new Gtk.Button({label: 'Expand all'});
    actions.append(all);
    const expanded = new Set();
    let nodeCount = 0;
    all.connect('clicked', () => {
        const tree = list.model.get_model();
        if (tree.get_n_items() === nodeCount) {
            for (let i = tree.get_n_items() - 1; i >= 0; i--)
                tree.get_row(i).expanded = false;
        } else {
            // The flattened length grows as children become visible.
            for (let i = 0; i < tree.get_n_items(); i++) {
                const row = tree.get_row(i);
                if (row.is_expandable())
                    row.expanded = true;
            }
        }
    });
    function updateAction(tree) {
        all.label = tree.get_n_items() === nodeCount ? 'Collapse all' : 'Expand all';
    }

    function refresh() {
        const hidden = toggle.active ? 0 : reply.loaded - reply.visible;
        const total = reply.state.kind === 'partial'
            ? 'Partial list · ' + reply.loaded + ' of ' + reply.total + ' entries'
            : reply.total + (reply.total === 1 ? ' entry' : ' entries');
        count.label = total + (hidden ? ' · ' + hidden + ' hidden' :
            toggle.visible ? ' · Showing hidden items' : '');
        const selected = list.model?.selected_item?.get_item().index;
        const previous = list.model?.get_model();
        for (let i = 0; i < (previous?.get_n_items() ?? 0); i++) {
            const row = previous.get_row(i);
            if (row.expanded)
                expanded.add(row.get_item().index);
            else
                expanded.delete(row.get_item().index);
        }
        const roots = Gio.ListStore.new(Item);
        nodeCount = 0;
        for (const item of items)
            item.children = Gio.ListStore.new(Item);
        for (const item of items) {
            const {hidden: concealed, parent} = item.data;
            if (concealed && !toggle.active)
                continue;
            const store = parent === null ? roots : items[parent].children;
            store.append(item);
            nodeCount++;
        }
        const tree = Gtk.TreeListModel.new(roots, false, false,
            item => item.children.get_n_items() ? item.children : null);
        all.visible = nodeCount > roots.get_n_items();
        tree.connect('items-changed', updateAction);
        updateAction(tree);
        list.model = Gtk.SingleSelection.new(tree);
        for (let i = 0; i < tree.get_n_items(); i++) {
            const row = tree.get_row(i);
            const index = row.get_item().index;
            if (expanded.has(index))
                row.expanded = true;
            if (selected === index)
                list.model.selected = i;
        }
    }
    toggle.connect('toggled', refresh);
    refresh();
    return box;
}

// Keep the deadline active through EOF and process exit. Never buffer arbitrary
// stderr, show reader diagnostics or run a command line through a shell.
async function readReply(process, cancel) {
    const pipe = process.get_stdout_pipe();
    const bytes = new Uint8Array(maxBytes);
    let used = 0;
    for (;;) {
        const block = await new Promise((resolve, reject) => {
            pipe.read_bytes_async(16384, GLib.PRIORITY_DEFAULT, cancel, (input, result) => {
                try {
                    resolve(input.read_bytes_finish(result));
                } catch (error) {
                    reject(error);
                }
            });
        });
        if (block.get_size() === 0)
            break;
        if (used + block.get_size() > maxBytes)
            throw new Error('Reply too long');
        bytes.set(block.get_data(), used);
        used += block.get_size();
    }
    await new Promise((resolve, reject) => {
        process.wait_check_async(cancel, (child, result) => {
            try {
                resolve(child.wait_check_finish(result));
            } catch (error) {
                reject(error);
            }
        });
    });
    const data = JSON.parse(new TextDecoder('utf-8', {fatal: true}).decode(bytes.subarray(0, used)));
    if (data.version !== 1)
        throw new Error('Unrecognized preview protocol');
    return data;
}

export const Klass = GObject.registerClass({Implements: [Renderer]},
class ArcForgeArchive extends Adw.Bin {
    constructor(file, info) {
        super();
        this._io = new Gio.Cancellable();
        this._actions = new Gtk.Box({halign: Gtk.Align.END, valign: Gtk.Align.END});
        // Sushi caches a previous match as a parent MIME type. Inspect the
        // actual selection again before starting a reader for a ZIP subtype.
        const type = info.get_content_type() ??
            info.get_attribute_as_string(Gio.FILE_ATTRIBUTE_STANDARD_FAST_CONTENT_TYPE);
        if (type !== 'application/zip') {
            this.child = notice('Preview unavailable', 'This viewer lists ZIP archives only.');
            this.markReady();
            return;
        }
        this.child = notice('Reading archive…', 'Loading the list of entries.', 'folder-symbolic');
        this.markReady();
        this._timer = GLib.timeout_add(GLib.PRIORITY_DEFAULT, 4000, () => {
            this._timer = 0;
            this._discard('The preview timed out.');
            return GLib.SOURCE_REMOVE;
        });
        this._start(file);
    }

    get toolbar() {
        return this._actions;
    }

    async _start(file) {
        try {
            // Keep GFile's escaped bytes through argv. Calling get_path() here
            // would require a lossless conversion to a JavaScript string.
            const uri = file.get_uri();
            if (!file.is_native() || !uri.startsWith('file:///'))
                return this._discard('Only local ZIP files can be previewed.');
            if (!Gio.File.new_for_uri(uri).equal(file))
                return this._discard('The file name cannot be passed to the previewer.');
            const fs = await new Promise((resolve, reject) => {
                file.query_filesystem_info_async('filesystem::remote', GLib.PRIORITY_DEFAULT, this._io,
                    (source, result) => {
                        try {
                            resolve(source.query_filesystem_info_finish(result));
                        } catch (error) {
                            reject(error);
                        }
                    });
            });
            if (this._io.is_cancelled())
                return;
            if (!fs.has_attribute('filesystem::remote') || fs.get_attribute_boolean('filesystem::remote'))
                return this._discard('Only local ZIP files can be previewed.');
            this._monitor = file.monitor_file(Gio.FileMonitorFlags.WATCH_MOVES, this._io);
            this._monitor.connect('changed', () => this._discard(failure({kind: 'source_changed'})));
            this._child = Gio.Subprocess.new([helper.get_path(), uri],
                Gio.SubprocessFlags.STDOUT_PIPE | Gio.SubprocessFlags.STDERR_SILENCE);
            const data = await readReply(this._child, this._io);
            this._child = null;
            if (!this._io.is_cancelled() && !this.cancellable.is_cancelled()) {
                this._removeTimer();
                this.child = contents(data, this._actions);
            }
        } catch (_error) {
            this._discard('The archive index could not be read.');
        }
    }

    _removeTimer() {
        if (this._timer)
            GLib.Source.remove(this._timer);
        this._timer = 0;
    }

    _discard(message) {
        if (this._io.is_cancelled())
            return;
        this.stop();
        if (!this.cancellable.is_cancelled())
            this.child = notice('Preview unavailable', message);
    }

    stop() {
        this._removeTimer();
        this._io.cancel();
        const button = this._actions.get_first_child();
        if (button)
            this._actions.remove(button);
        this._monitor?.cancel();
        this._monitor = null;
        this._child?.force_exit();
        this._child = null;
    }

    cleanup() {
        this.stop();
    }
});
