#!/system/bin/sh
# late_start service: start the AudioRoute guard daemon once boot completes.
MODDIR=${0%/*}

until [ "$(getprop sys.boot_completed)" = "1" ]; do sleep 2; done
sleep 3

# 'start' self-backgrounds (nohup) and is pidfile-guarded against duplicates.
"$MODDIR/bin/audioroute" start
