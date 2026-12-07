[ "$API" -lt 29 ] && abort "! AudioRoute requires Android 10 (API 29) or newer."

ui_print "- Device ABI: $ARCH (API $API)"

# Stop a running daemon from a previous version before updating
if [ -f /data/adb/audioroute/daemon.pid ]; then
  kill "$(cat /data/adb/audioroute/daemon.pid)" 2>/dev/null
fi

# Pick the right prebuilt Rust binary for this ABI
if [ -f "$MODPATH/bin/$ARCH/audioroute" ]; then
  cp -f "$MODPATH/bin/$ARCH/audioroute" "$MODPATH/bin/audioroute"
else
  abort "! No audioroute binary bundled for ABI '$ARCH'."
fi
rm -rf "$MODPATH/bin/arm" "$MODPATH/bin/arm64" "$MODPATH/bin/x64" "$MODPATH/bin/x86"

[ -f "$MODPATH/bridge/bridge.dex" ] || abort "! bridge.dex missing — build the module first (scripts/build.sh or CI)."

set_perm "$MODPATH/bin/audioroute" 0 0 0755
set_perm "$MODPATH/bridge/bridge.dex" 0 0 0644
mkdir -p /data/adb/audioroute

if [ "$API" -lt 31 ]; then
  ui_print "! Android 11 or older: preferred-device routing may be unavailable;"
  ui_print "  AudioRoute will fall back to legacy force-use routing."
fi

ui_print "- Installed. Reboot, then open the module WebUI to pick sources."
ui_print "- Guard daemon auto-starts at boot (service.sh)."
