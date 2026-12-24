# BinDock Module template — Go (not build-verified)

The current build machine has no Go toolchain; this template is sample source
written against the contract, **not built or verified**. Build it on a machine
with Go:

```sh
go build -o my-go-app .
```

Then import `bindock.toml` + deploy the binary as described in the Developer
Guide.
