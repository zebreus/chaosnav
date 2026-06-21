# NixOS VM smoke test: boots a machine running the service via the module and
# checks the HTTP endpoints respond. Consumed by `testers.runNixOSTest`.
self:
{ lib, ... }:
{
  name = "chaosnav-vm-smoke";

  nodes.server =
    { ... }:
    {
      imports = [ self.nixosModules.default ];

      services.chaosnav = {
        enable = true;
        settings.PORT = 8080;
      };
    };

  testScript = ''
    start_all()

    # Service comes up and binds its port.
    server.wait_for_unit("chaosnav.service")
    server.wait_for_open_port(8080)

    # The server renders the app shell at the root.
    server.succeed("curl -sf http://127.0.0.1:8080/ | grep -qi '<html'")

    # A hashed client asset from public/ is actually served. This proves the
    # server resolves its bundle directory (relative to the binary, not the cwd),
    # which the SSR shell above would not catch on its own.
    asset = server.succeed(
        "curl -sf http://127.0.0.1:8080/ | grep -oE '/assets/[^\"]+\\.js' | head -n1"
    ).strip()
    assert asset, "index.html referenced no /assets/*.js bundle"
    server.succeed(f"curl -sf -o /dev/null http://127.0.0.1:8080{asset}")

    # The live-content server function returns the schedule snapshot object.
    # Assert the shape (entries + the generated_at stamp the stale badge needs),
    # not the contents, so this survives the feed replacing the built-in sample.
    server.succeed("curl -sf http://127.0.0.1:8080/api/schedule | grep -q '\"entries\"'")
    server.succeed("curl -sf http://127.0.0.1:8080/api/schedule | grep -q '\"generated_at\"'")

    # PWA layer: the service worker and manifest are served at the site *root*
    # (not under /assets/), so the worker's scope covers the whole origin.
    server.succeed("curl -sf http://127.0.0.1:8080/sw.js | grep -q 'caches'")
    server.succeed("curl -sf -o /dev/null http://127.0.0.1:8080/manifest.webmanifest")

    # Admin layer: the console renders its gate, and the admin data endpoint is
    # closed (returns null) without a session — auth is server-side, not routing.
    server.succeed("curl -sf http://127.0.0.1:8080/admin | grep -qi '<html'")
    server.succeed("curl -sf http://127.0.0.1:8080/api/admin/data | grep -q 'null'")
  '';
}
