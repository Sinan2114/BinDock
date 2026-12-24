# Recipe: backup and restore BinDock (home + app DATA_DIR)

BinDock does not yet have built-in backup automation (`backup_paths` in a
manifest is only a declaration). This recipe uses `restic` (or plain `tar`) to
back up everything you need. Test restores regularly!

## What to back up

| Path | Why |
|---|---|
| `/var/lib/bindock/panel.db` | Apps, tokens hashes, releases, audit |
| `/var/lib/bindock/master.key` | **Required** to decrypt env secrets |
| `/var/lib/bindock/admin-token.txt` | Current admin token (or store it in your password manager) |
| `/var/lib/bindock/apps/<name>/data/` | App `DATA_DIR` (or paths in `backup_paths`) |
| `/var/lib/bindock/apps/<name>/releases/` | Optional: binaries can be redeployed |
| `/var/lib/bindock/apps/<name>/env.vars` | Env file; can be regenerated from DB |

Do **not** rely on a DB copy without `master.key`: losing the key means stored
secrets cannot be decrypted.

## Consistent SQLite backup

Stop the panel briefly (or use `sqlite3 .backup` if installed):

```sh
sudo systemctl stop bindock-panel
sudo cp /var/lib/bindock/panel.db /var/lib/bindock/panel.db.bak
# include -wal/-shm if present, or let restart checkpoint
sudo systemctl start bindock-panel
```

Better: use SQLite online backup:

```sh
sqlite3 /var/lib/bindock/panel.db ".backup '/tmp/panel.db.bak'"
```

## Restic example

```sh
export RESTIC_REPOSITORY=s3:s3.amazonaws.com/your-bucket/bindock
export RESTIC_PASSWORD_FILE=/root/.restic-pass

restic init   # once
restic backup \
  /var/lib/bindock/panel.db \
  /var/lib/bindock/master.key \
  /var/lib/bindock/admin-token.txt \
  /var/lib/bindock/apps \
  --exclude /var/lib/bindock/apps/*/env \
  --exclude /var/lib/bindock/staging
```

Schedule with a systemd timer or cron. Keep at least one off-site copy.

## Restore to a fresh VPS

1. Install BinDock with `deploy/install.sh` (creates user/dirs/units) but do not
   initialize a fresh DB if restoring an existing one.
2. Stop services:
   ```sh
   sudo systemctl stop bindock-panel bindock-agent
   ```
3. Restore files preserving ownership/modes:
   ```sh
   restic restore latest --target /
   sudo chown -R bindock:bindock /var/lib/bindock
   sudo chmod 600 /var/lib/bindock/master.key /var/lib/bindock/panel.db /var/lib/bindock/admin-token.txt
   sudo chmod 711 /var/lib/bindock /var/lib/bindock/apps
   sudo chmod 700 /var/lib/bindock/staging
   ```
4. If you restored `/var/lib/bindock/apps`, ensure app user ownership:
   for each app, `sudo chown -R app-<name>:app-<name> /var/lib/bindock/apps/<name>/data`
   (the agent re-applies this on next systemd start/activate as well).
5. Start `bindock-agent` and `bindock-panel`; verify `/healthz`, apps, logs.
6. Re-deploy any missing releases from your CI artifacts if you did not restore
   `releases/`.

## Per-app `DATA_DIR` only

If you only need app data, back up `/var/lib/bindock/apps/<name>/data` (or the
paths declared in `backup_paths` relative to `DATA_DIR`). Restoring requires the
matching panel DB/app declaration and master key for env secrets.
