# Privacy policy

Reckon does not collect personal data. It has no accounts, no analytics, no
crash reporting and no advertising. Your sheets, settings and plugins stay
on your device, in folders you can see (Settings › Sheets shows where). If
you choose a folder in iCloud Drive, Dropbox or OneDrive, that service syncs
the files under its own terms.

## What Reckon downloads, and how to turn it off

The desktop app makes two kinds of request on its own. Each one only
downloads public information; nothing about you or your sheets is sent.
Like any web request, it shows the service your IP address and that
Reckon asked.

| What | From | When | Turn off |
|------|------|------|----------|
| Exchange rates | [ExchangeRate-API](https://www.exchangerate-api.com) (`open.er-api.com`) and [CoinGecko](https://www.coingecko.com) (`api.coingecko.com`) | When the saved rates are more than 12 hours old | Settings › Exchange rates › Update rates online |
| Update check | GitHub (`api.github.com`) | Once a day | Settings › Updates › Check for updates automatically |

With both turned off, the desktop app makes no network requests unless you
ask it to: Check Now, Install and Restart, or a link you click.

When you choose **Install and Restart**, Reckon downloads the new version
from GitHub (`github.com`).

The command-line tool downloads rates only when you run
`reckon --update-rates`. The iOS and Android apps download exchange rates
from the same two services.

## The services' own policies

- ExchangeRate-API: [terms of use](https://www.exchangerate-api.com/terms)
- CoinGecko: [privacy policy](https://www.coingecko.com/en/privacy)
- GitHub: [privacy statement](https://docs.github.com/en/site-policy/privacy-policies/github-general-privacy-statement)

## Contact

Questions about privacy: help@appliedsyntax.io, or
[open an issue](https://github.com/appliedsyntax/reckon/issues).
