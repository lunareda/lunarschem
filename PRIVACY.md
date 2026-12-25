<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# Privacy

FerroSchem does not collect personal data. It has no accounts, no analytics, no crash reporting
and no advertising, and it sends nothing about you or your designs to the FerroSchem project.

## What stays on your device

Your schematics, symbols, libraries, simulation results, settings and undo history stay on your
device: in your files and the app's settings folder on the desktop, and in the browser's storage on
your device for the web app.

AI service keys are kept in the system keychain by the desktop app. The web app keeps them in
memory only, until the page is closed.

## When FerroSchem connects to the internet

- **Update check (desktop app).** Once a day the app downloads a small list of the newest release
  from GitHub, which sees your network address and the app version. Turn it off in
  Preferences > Updates. An update is downloaded only when you click Download.
- **Downloads you start.** The SkyWater 130 nm library pack, model files a design refers to (after
  you approve each address), and AI models come from the address shown before the download.
- **AI features, when you set them up.** When you use the assistant, your messages and the parts of
  the design it reads go to the AI service you chose, under that service's own privacy terms.
  Models running on your own computer keep everything on it. With "Show AI features" turned off,
  nothing is sent.
- **The web app** is loaded from `schem.ferromicro.org`, hosted on GitHub Pages; GitHub may log the
  visit as described in its privacy statement.

Links in the app, such as release notes, open in your web browser.

## Questions

Open an issue at <https://github.com/ferromicro/ferroschem/issues>.
