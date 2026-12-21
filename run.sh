#!/usr/bin/env bash
export LD_PRELOAD="/usr/lib64/libgtk4-layer-shell.so.0${LD_PRELOAD:+:$LD_PRELOAD}"
exec python3 "/home/aleixbertranandreu/Apps/PodStudio/app.py" "$@"
