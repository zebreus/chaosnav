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

    # The live-content server function returns a JSON array. Assert the shape,
    # not the stub contents, so this survives the importer replacing the stub.
    server.succeed("curl -sf http://127.0.0.1:8080/api/schedule | grep -q '^\\['")
  '';
}
