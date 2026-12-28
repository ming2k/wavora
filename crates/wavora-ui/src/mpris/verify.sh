set -euxo pipefail
name=$1
player=org.mpris.MediaPlayer2.Player
gdbus wait --session --timeout 5 "$name"
args=(--session --dest "$name" --object-path /org/mpris/MediaPlayer2)
call() { gdbus call "${args[@]}" --method "$@"; }
get() { call org.freedesktop.DBus.Properties.Get "$player" "$1"; }
setprop() { call org.freedesktop.DBus.Properties.Set "$player" "$1" "$2"; }
gdbus monitor "${args[@]}" >signals &
monitor=$!
trap 'kill "$monitor" || true' EXIT
call org.freedesktop.DBus.Properties.GetAll org.mpris.MediaPlayer2 | grep Wavora
get PlaybackStatus | grep Stopped
call "$player.Play"
until get PlaybackStatus | grep Playing; do :; done
get Metadata | grep xesam:title
until get Metadata | grep -F "xesam:asText': <'First line\nNext line\nFirst line'>"; do :; done
call "$player.Pause"
until get PlaybackStatus | grep Paused; do :; done
track=$(get Metadata | sed -n "s/.*objectpath '\([^']*\)'.*/\1/p")
call "$player.SetPosition" "$track" 3000000
get Position | grep 'int64 3000000'
call "$player.Seek" 2000000
get Position | grep 'int64 5000000'
call "$player.Next"
get PlaybackStatus | grep Paused
metadata=$(get Metadata)
[[ "$metadata" == *"Song 2"* && "$metadata" != *"xesam:asText"* ]]
call "$player.Previous"
setprop Volume '<0.375>'
get Volume | grep 0.375
setprop Rate '<1.5>'
setprop Shuffle '<true>'
setprop LoopStatus "<'Track'>"
get Shuffle | grep false
call "$player.Stop"
get PlaybackStatus | grep Stopped
grep "PropertiesChanged.*xesam:asText" signals
grep Seeked signals
