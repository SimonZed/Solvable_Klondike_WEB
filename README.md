# Solvable Klondike, web version

A Klondike solitaire game for the browser of a computer, where every deal can
be won. It is the Rust and egui
[desktop game](https://github.com/SimonZed/Solvable_Klondike), built as
WebAssembly. The site is made of plain files: no server program, no account.

**[Play now](https://simonzed.github.io/Solvable_Klondike_WEB/)** — on a
computer, with nothing to install. It needs a recent browser with WebGL. It is
not made for phones.

- 2,500 prepared deals, 250 for each level of draw one and draw three, on top of
  the 45 of the starter pack. Every solution was replayed to a win.
- Deals by number or at random are solved on request before they are offered.
- The game in progress, the statistics, the won deals and the settings are kept
  in the browser. Erasing the site data erases them. One tab plays at a time.

## Essayer le jeu sur ton ordinateur

1. Double-clique sur `Jouer.bat`. La première fois, il prépare un petit serveur.
2. Le jeu s'ouvre dans ton navigateur, à l'adresse http://127.0.0.1:8080.
3. Pour arrêter, ferme la fenêtre noire.

Ouvrir `index.html` par un double-clic ne fonctionne pas : le navigateur l'interdit.

## Build

Once:

```powershell
rustup target add wasm32-unknown-unknown
cargo install trunk --locked
```

Then:

```powershell
trunk build                 # writes the site to dist
trunk serve                 # or: builds, shows it at http://127.0.0.1:8080 and follows changes
cargo test --release        # the tests, in a native build
cargo run --release --example gen_bank -- 250      # prepares the deals again (about 15 minutes)
cargo run --release --example solve_range -- 3 1 100
```

`gen_bank` goes on where it stopped if it is interrupted. The tests expect 250 deals
per level.

`solve_range` gives the solver's answers in a native build, to compare with those
of the Web Worker.

## Parts

| Place | What it is |
|---|---|
| `index.html` | The page: canvas, loading, failure and small window messages |
| `src/main.rs`, `src/tutorial.rs` | The interface |
| `src/jobs.rs`, `src/bin/worker.rs` | Long calculations, in a Web Worker |
| `src/storage.rs` | What the browser keeps between two visits |
| `src/bank.rs`, `assets/deals` | The prepared deals, fetched level by level |
| `src/audio_web.rs` | The music player (`src/audio.rs` is for the native build) |
| `src/deal_request.rs` | Numbered, random and by-level deals |
| other files in `src` | Rules, solver, pool, statistics, theme, music |
| `assets/fonts` | Free fonts and their licences |
| `tools/serve.rs`, `Jouer.bat` | Show the finished site on this computer |

## Publish

The site is served by GitHub Pages from the `gh-pages` branch, which holds the
content of `dist` and an empty `.nojekyll` file. Any other host of plain files works too, over
HTTPS. After an update, replace all the files together.

## Credits

Cards are drawn by the program. Headings use Gelasio (SIL Open Font License); a
few signs come from DejaVu Sans. The five pieces of music are original, composed
by Claude for this game.

## License

MIT, see [LICENSE](LICENSE). The licenses of the components contained in the
page are in [THIRD-PARTY-LICENSES.txt](THIRD-PARTY-LICENSES.txt).
