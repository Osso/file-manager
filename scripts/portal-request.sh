#!/bin/sh
# Sends one real XDG portal FileChooser request inside a private smoke session.
# Run as the scripts/smoke.sh "binary" under dbus-run-session, so the portal, the
# termfilechooser backend and the picker use a private bus and a private display:
#
#   out=$(mktemp -d)
#   PORTAL_DIR="$HOME" PORTAL_OPTIONS="{'multiple': <true>}" PORTAL_LOG="$out/response.txt" \
#     XDG_RUNTIME_DIR=$(mktemp -d) dbus-run-session -- scripts/smoke.sh scripts/portal-request.sh OpenFile "$out" [steps...]
#
# The smoke start-dir argument is the portal method (OpenFile, SaveFile, SaveFiles).
# PORTAL_DIR is the chooser default_dir. The portal Response (code and results) goes to PORTAL_LOG.
set -eu
method=$1
: "${PORTAL_LOG:?}" "${PORTAL_DIR:?}"
cfg=$XDG_CONFIG_HOME
mkdir -p "$cfg/xdg-desktop-portal" "$cfg/xdg-desktop-portal-termfilechooser"
printf '[preferred]\ndefault=gtk\norg.freedesktop.impl.portal.FileChooser=termfilechooser\n' \
    >"$cfg/xdg-desktop-portal/portals.conf"
cat >"$cfg/xdg-desktop-portal-termfilechooser/config.toml" <<EOF
[filechooser]
terminal = ""
chooser = "$HOME/.local/bin/file-manager-portal-filechooser --chooser-file"
default_dir = "$PORTAL_DIR"
EOF
# Activated services (portal, backend) must see the private display and config.
dbus-update-activation-environment XDG_CONFIG_HOME XDG_DATA_HOME XDG_CACHE_HOME XDG_STATE_HOME \
    XDG_RUNTIME_DIR WAYLAND_DISPLAY VK_DRIVER_FILES LIBGL_ALWAYS_SOFTWARE
# Start the services directly (not by activation) so their logs land beside PORTAL_LOG.
/usr/bin/xdg-desktop-portal-termfilechooser -l debug >"$PORTAL_LOG.backend" 2>&1 &
/usr/lib/xdg-desktop-portal -v >"$PORTAL_LOG.portal" 2>&1 &
sleep 2
# The portal cancels a request when its caller leaves the bus, so the client stays
# connected until the Response signal arrives and writes "<code> <results>" to PORTAL_LOG.
exec /usr/bin/python3 - "$method" "${PORTAL_OPTIONS:-{\}}" "$PORTAL_LOG" <<'EOF'
import sys
from gi.repository import Gio, GLib
method, options, log = sys.argv[1:]
bus = Gio.bus_get_sync(Gio.BusType.SESSION)
loop = GLib.MainLoop()
def on_response(_conn, _sender, _path, _iface, _signal, params):
    code, results = params.unpack()
    with open(log, "w") as out:
        out.write(f"{code} {results}\n")
    loop.quit()
bus.signal_subscribe("org.freedesktop.portal.Desktop", "org.freedesktop.portal.Request", "Response",
                     None, None, Gio.DBusSignalFlags.NONE, on_response)
args = GLib.Variant.new_tuple(GLib.Variant("s", ""), GLib.Variant("s", f"Portal {method}"),
                              GLib.Variant.parse(GLib.VariantType("a{sv}"), options))
bus.call_sync("org.freedesktop.portal.Desktop", "/org/freedesktop/portal/desktop",
              "org.freedesktop.portal.FileChooser", method, args, None, Gio.DBusCallFlags.NONE, -1, None)
loop.run()
EOF
