# Recipe: private BinDock panel over Tailscale (no public ports)

Best for a personal/small-team VPS where you want the panel reachable only from
your devices and apps reachable over the tailnet or through Caddy.

## 1. Install Tailscale on the VPS

```sh
curl -fsSL https://tailscale.com/install.sh | sh
sudo tailscale up
tailscale ip -4
```

## 2. Keep BinDock bound to localhost

The default panel service binds `127.0.0.1:10099`. That is fine: Tailscale
`serve` proxies from the tailnet to localhost securely.

```sh
# on the VPS: expose the panel only inside your tailnet
sudo tailscale serve --bg 10099
tailscale serve status
```

Open the printed `https://<machine>.<tailnet>.ts.net` URL from any device in
your tailnet. The admin token is still required.

Alternatively use an SSH tunnel (works without Tailscale):

```sh
ssh -L 10099:127.0.0.1:10099 root@YOUR_VPS
# browse http://127.0.0.1:10099
```

## 3. Reach apps

- **Private apps** (`public_mode = "private"`): use an SSH tunnel or Tailscale
  serve per port, e.g. `sudo tailscale serve --bg --set-path /app 10100` (check
  the path semantics of `tailscale serve` for your version).
- **Apps for the public** (`public_mode = "domain"`): use Caddy +
  `forward_auth` as in `templates/recipes/caddy-forward-auth.md`.
- **Apps with their own auth** (`public_mode = "port"`): bind only to
  `127.0.0.1`; expose deliberately via Caddy or a tunnel.

## 4. Hardening notes

- Never expose port `10099` directly on the public interface; keep the panel on
  localhost/tailnet only.
- `deploy/install.sh` sets `/var/lib/bindock` and `apps` to `711` and `staging`
  to `700`; keep `master.key`, `admin-token.txt`, and `.env` secrets private.
- Remove devices from your tailnet when no longer needed, and rotate tokens
  with `DELETE /api/tokens/<id>` if a device is lost.
