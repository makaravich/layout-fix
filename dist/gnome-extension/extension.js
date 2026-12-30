// Layout Fix helper: a D-Bus object inside GNOME Shell for the layout-fix
// service, which cannot switch input sources or see the focused window on
// its own under Wayland. Exported on the shell's own connection
// (org.gnome.Shell) at /io/github/makaravich/LayoutFix.

import Gio from 'gi://Gio';
import {Extension} from 'resource:///org/gnome/shell/extensions/extension.js';
import * as Keyboard from 'resource:///org/gnome/shell/ui/status/keyboard.js';

const PATH = '/io/github/makaravich/LayoutFix';
const IFACE = `
<node>
  <interface name="io.github.makaravich.LayoutFix.Shell">
    <method name="List"><arg type="a(ss)" direction="out"/></method>
    <method name="Current"><arg type="i" direction="out"/></method>
    <method name="Activate">
      <arg type="u" direction="in"/>
      <arg type="b" direction="out"/>
    </method>
    <method name="ActiveWindow"><arg type="s" direction="out"/></method>
    <property name="Version" type="u" access="read"/>
  </interface>
</node>`;

class Service {
    // Keyboard layouts (not IBus input methods), in the user's order.
    _sources() {
        const manager = Keyboard.getInputSourceManager();
        return Object.values(manager.inputSources)
            .filter(s => s.type === 'xkb')
            .sort((a, b) => a.index - b.index);
    }

    List() {
        return this._sources().map(s => {
            const [layout, variant = ''] = s.id.split('+');
            return [layout, variant];
        });
    }

    Current() {
        const current = Keyboard.getInputSourceManager().currentSource;
        return this._sources().indexOf(current);
    }

    Activate(index) {
        const source = this._sources()[index];
        if (!source)
            return false;
        source.activate(true);
        return true;
    }

    ActiveWindow() {
        const window = global.display.focus_window;
        return window ? window.get_wm_class() ?? '' : '';
    }

    get Version() {
        return 1;
    }
}

export default class LayoutFixExtension extends Extension {
    enable() {
        this._dbus = Gio.DBusExportedObject.wrapJSObject(IFACE, new Service());
        this._dbus.export(Gio.DBus.session, PATH);
    }

    disable() {
        this._dbus?.unexport();
        this._dbus = null;
    }
}
