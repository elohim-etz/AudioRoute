#!/system/bin/sh
# Clean shutdown + data removal on module uninstall.
MODDIR=${0%/*}

if [ -f /data/adb/audioroute/daemon.pid ]; then
  kill "$(cat /data/adb/audioroute/daemon.pid)" 2>/dev/null
fi
# Restore stock routing before leaving (best effort)
[ -x "$MODDIR/bin/audioroute" ] && "$MODDIR/bin/audioroute" reset >/dev/null 2>&1
rm -rf /data/adb/audioroute
