# Contributing

labdeck is one server and one web page, shown by a browser or by an app for each system. Features belong to the server and the page, so that every device has the same ones. The apps connect to the server and give the page a window.

| Part | Where | Who decides |
|---|---|---|
| Server | `server/`, `crates/` | [@OR0T](https://github.com/OR0T) |
| Page | `web/` | @OR0T |
| App code every system uses: the connection and its retries, the proxy, the rules for addresses, the connection screen | `mac/src-tauri/src/`, `mac/ui/` | @OR0T |
| App code of one system: running SSH, windows and menus, installing updates | files of their own beside it, or behind `cfg(target_os = "…")` | the contributor who looks after that system, reviewed by @OR0T |
| Versions, releases, signing | `.github/`, version numbers | @OR0T |

`mac/` keeps its name while the Windows app is added to it.

## Pull requests

- Open them from a fork, against `main`. @OR0T reviews and merges them.
- Keep one problem to a pull request, and changes to shared code apart from changes to one system.
- Open an issue before a large change, or one to the server or the page that an app needs.
- Solve a problem of one system in that system's code first. If shared code has to change, say why, and add a test that runs without a server or a key.
- Leave version numbers alone. One number is used for the server and every app, and it is raised at release.

[docs/development.md](docs/development.md) says how to build and test the server and the page, and [mac/README.md](mac/README.md) the app.

## Keeping the apps and the server working together

The app and the server are updated at different times, so each has to work with an older one of the other.

- What an app expects of the server is listed in [mac/README.md](mac/README.md#what-the-app-expects-of-the-server) and tested in `server/tests/app.rs`. A change that breaks one of these tests breaks apps people already have. Add to the list and to the test when an app starts to rely on something new.
- An app shows the page as the server sends it. It does not add features to it or change how it looks.
- A pull request that changes shared app code has to pass the tests on macOS and Windows, once the Windows build is there.
- Each system has its own release job and its own update file. A build that fails on one does not hold up the others.

## Licence

labdeck is under [AGPL-3.0-only](LICENSE), and a commercial licence is offered beside it ([NOTICE](NOTICE)). By opening a pull request you confirm that you may contribute the work, offer it under AGPL-3.0-only, and allow the copyright holder named in NOTICE to offer it under the commercial licence too. You keep the copyright to your work. Say so in the description of your first pull request.
