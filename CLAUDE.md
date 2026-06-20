# chaosnav — agent notes

## Testing UI changes

After any change that affects the UI, **verify it in the browser with Chrome**
(the `claude-in-chrome` tools) — don't rely on the code compiling.

1. Start the dev server: `dx serve --platform web --offline`
   (`--offline` is required on this machine — `cargo metadata` otherwise stalls.)
2. Open the app in Chrome (default `http://localhost:8080`), interact with the
   change, and screenshot it to confirm it looks and behaves as intended.
3. Stop the server when done. Don't leave a stray `dx serve`/`server` process
   running — two of them fight over the same binary (`Text file busy`).

## Notes

- This is a Dioxus 0.7 fullstack app; `cargo run` can't run it (use `dx`).
- `wasm-bindgen` is pinned to match the `dx`-bundled CLI — see `Cargo.toml`.
