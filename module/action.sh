#!/system/bin/sh
MODDIR=${0%/*}
BIN="$MODDIR/bin/audioroute"

CUR="$("$BIN" get enabled 2>/dev/null)"
if [ "$CUR" = "on" ]; then
  "$BIN" set enabled off >/dev/null 2>&1
  echo "AudioRoute: OFF — system auto-routing restored"
else
  "$BIN" set enabled on >/dev/null 2>&1
  echo "AudioRoute: ON — your selected sources are enforced"
fi
echo ""
"$BIN" status
