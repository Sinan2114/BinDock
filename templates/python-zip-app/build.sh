#!/bin/sh
# Build python-zip-app.zip with the layout BinDock expects (uses Python stdlib).
set -eu
cd "$(dirname "$0")"
rm -f python-zip-app.zip
python3 - <<'PY'
import zipfile
with zipfile.ZipFile("python-zip-app.zip", "w", zipfile.ZIP_DEFLATED) as z:
    z.write("bindock.toml", "bindock.toml")
    z.write("bin/python-app", "bin/python-app")
    z.write("files/worker.py", "files/worker.py")
PY
echo "built $(pwd)/python-zip-app.zip"
