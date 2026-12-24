// Template BinDock Module (Go, no dependencies).
// NOTE: the current build machine has no Go toolchain, so this template has
// NOT been built/verified; the code follows the contract in docs/DEVELOPER-GUIDE.md.
package main

import (
	"fmt"
	"log"
	"net/http"
	"os"
	"os/signal"
	"syscall"
)

func env(key, def string) string {
	if v := os.Getenv(key); v != "" {
		return v
	}
	return def
}

func main() {
	host := env("HOST", "127.0.0.1")
	port := env("PORT", "18080")
	dataDir := env("DATA_DIR", ".")
	appName := env("APP_NAME", "my-go-app")
	version := env("BINDOCK_VERSION", "dev")
	_ = os.MkdirAll(dataDir, 0o755)

	mux := http.NewServeMux()
	mux.HandleFunc("/health", func(w http.ResponseWriter, r *http.Request) {
		w.Header().Set("Content-Type", "application/json")
		fmt.Fprintf(w, `{"ok":true,"app":%q,"version":%q}`, appName, version)
	})
	mux.HandleFunc("/", func(w http.ResponseWriter, r *http.Request) {
		fmt.Fprintf(w, "hello from %s %s\n", appName, version)
	})

	srv := &http.Server{Addr: host + ":" + port, Handler: mux}
	go func() {
		sig := make(chan os.Signal, 1)
		signal.Notify(sig, syscall.SIGTERM, syscall.SIGINT)
		<-sig
		log.Printf("[%s] SIGTERM, shutting down", appName)
		_ = srv.Close()
	}()
	log.Printf("[%s] %s listening on %s:%s data_dir=%s", appName, version, host, port, dataDir)
	if err := srv.ListenAndServe(); err != nil && err != http.ErrServerClosed {
		log.Fatal(err)
	}
}
