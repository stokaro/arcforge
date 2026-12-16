// Positive control for an explicit ZIP registration in the isolated lab.
import Adw from 'gi://Adw';
import GObject from 'gi://GObject';
import {Renderer} from 'resource://org/gnome/NautilusPreviewer/plugin-api-1.js';

export const contentTypes = ['application/zip'];
export const Klass = GObject.registerClass({Implements: [Renderer]},
class ExistingZipViewer extends Adw.Bin {
    constructor() {
        super({child: new Adw.StatusPage({title: 'Existing ZIP viewer'})});
        this.markReady();
    }
});
