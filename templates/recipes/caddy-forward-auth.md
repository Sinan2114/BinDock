# Recipe: expose an app with Caddy + forward_auth

Keep the BinDock panel on localhost and expose only the apps you choose through
Caddy with automatic HTTPS. BinDock app tokens are verified by
`GET /auth/verify` via Caddy `forward_auth`.

## 1. Declare and deploy the app

```sh
PANEL=http://127.0.0.1:10099
ADMIN=$(sudo cat /var/lib/bindock/admin-token.txt)

# Option A: import an existing manifest and deploy its binary/zip
curl -X POST "$PANEL/api/apps/import" -H "Authorization: Bearer $ADMIN" \
  -H "Content-Type: text/plain" --data-binary @templates/rust-app/bindock.toml
```

Set `public_mode = "domain"` and `domain = "my-app.example.com"` in the
manifest (or via `PUT /api/apps/my-app`). Note the assigned port, e.g. `10100`.

## 2. Create an app token

```sh
curl -X POST "$PANEL/api/tokens" -H "Authorization: Bearer $ADMIN" \
  -H "Content-Type: application/json" \
  -d '{"name":"gateway","kind":"app","app_name":"my-app"}'
# -> {"ok":true,"token":"bd_app_...","kind":"app","scope":"access",...}
```

Save the token; it is shown only once.

## 3. Configure Caddy

See `deploy/Caddyfile.example`:

```caddyfile
my-app.example.com {
    forward_auth 127.0.0.1:10099 {
        uri /auth/verify
        header_up X-Bindock-App my-app
        copy_headers X-Bindock-Identity
    }
    reverse_proxy 127.0.0.1:10100
}
```

Reload Caddy after validating config (`caddy validate --config /etc/caddy/Caddyfile`
then `systemctl reload caddy`).

## 4. Verify

```sh
# Requires a valid app token for my-app
curl -i https://my-app.example.com/health \
  -H "Authorization: Bearer bd_app_..."
```

Rules:

- `X-Bindock-App` is set by Caddy via `header_up` — clients cannot spoof it.
- App tokens are tied to one app; using the wrong app name returns 401.
- The admin token is also accepted by `/auth/verify` for any app, but prefer
  giving clients an app token scoped to their app.
- Tokens in `Authorization` headers are forwarded by Caddy to the upstream app;
  ensure the app does not log headers containing secrets.
