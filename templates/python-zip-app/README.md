# Python zip-package template

A minimal Python app packaged as a BinDock zip package. It uses only the Python
standard library and reads `HOST`, `PORT`, `DATA_DIR`, `APP_NAME`,
`BINDOCK_VERSION`, and `BINDOCK_FILES_DIR` from the environment.

## Layout

```text
python-zip-app/
├── bindock.toml       # app declaration (name, health path, limits)
├── bin/python-app     # executable main "binary" (Python script, 0755)
├── files/worker.py    # bundled file exposed via $BINDOCK_FILES_DIR
├── build.sh           # builds python-zip-app.zip
└── README.md
```

`bin/python-app` is marked executable and starts with `#!/usr/bin/env python3`;
BinDock treats it as the app binary. The bundled `files/worker.py` is readable
through `$BINDOCK_FILES_DIR`.

## Build the zip

```sh
./build.sh
# creates python-zip-app.zip containing bindock.toml, bin/, files/
```

## Deploy

```sh
PANEL=http://127.0.0.1:10099
TOKEN=<admin-or-deploy-token>

# Declare the app (port auto-assigned in 10100-10999)
curl -X POST "$PANEL/api/apps/import" -H "Authorization: Bearer $TOKEN" \
  -H "Content-Type: text/plain" --data-binary @bindock.toml

# Deploy the zip package
curl -X POST "$PANEL/api/apps/python-demo/deploy?version=v1.0.0" \
  -H "Authorization: Bearer $TOKEN" --data-binary @python-zip-app.zip

curl http://127.0.0.1:10100/health
```

This template has no `pack.toml` because it needs no external dependencies;
add one if your app needs apt packages, pinned pip packages, or verification
commands (see `templates/pack.toml` and the Developer Guide).
