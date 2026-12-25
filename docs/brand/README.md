# ZTNET Brand Kit

The brand for **ZTNET**, the private network for your homelab, built as a thin layer over the official Tailscale clients, with its own per-app firewall.

The logo is **Node Z**: the Z of ZTNET drawn as four machines joined by links, in cream on a terracotta rounded square. The colours are chosen to look nothing like Tailscale, so ZTNET reads as its own product.

## What's Inside

- `logo/svg` and `logo/png`: every form of the logo.
  - `ztnet-icon`: the mark on its terracotta tile, the default. `-on-dark` is for very dark backgrounds, `-light` is the light tile for light surfaces.
  - `ztnet-lockup`: icon plus wordmark. Use this wherever there is room. `-white` is for dark backgrounds.
  - `ztnet-wordmark`: "ZTNET" alone, in Inter Display Bold converted to outlines (no font needed). `-white` is for dark backgrounds.
  - `ztnet-monochrome`: one colour on transparent, for themed icons, pinned tabs and print. `-white` is for dark backgrounds.
- `icons`: PNGs from 16 to 1024 px (`icon-*`) and on the light tile (`icon-light-*`), `favicon.ico` (16, 32, 48), `favicon.svg` and `favicon-dark.svg`, `apple-touch-icon-180.png`, `android-chrome-192.png` and `-512.png`, `maskable-192.png` and `-512.png`, `monochrome-432.png`, and a `site.webmanifest`.
- `social`: `github-avatar-500` and `banner-1280x640` (repo social preview, README header), plus a dark banner.
- `colors`: `palette.css` (CSS variables as light-dark() pairs), `tokens.json`, `palette.svg` and `palette.png`.

## Quick Use

Repo social preview: Settings, General, Social preview, upload `social/banner-1280x640.png`.

README header (paths assume the kit sits in `docs/brand/`):

```html
<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/brand/logo/svg/ztnet-lockup-white.svg">
    <img alt="ZTNET" src="docs/brand/logo/svg/ztnet-lockup.svg" width="280">
  </picture>
</p>
```

Website `<head>`:

```html
<link rel="icon" href="/favicon.ico" sizes="any">
<link rel="icon" href="/favicon.svg" type="image/svg+xml">
<link rel="apple-touch-icon" href="/apple-touch-icon-180.png">
<link rel="manifest" href="/site.webmanifest">
```

## Colours

Contrast is WCAG 2.x, against the canvas for text tokens and against accent-strong for on-accent.

| Token | Light | Dark | Use | Contrast |
| --- | --- | --- | --- | --- |
| canvas | #F8F4F1 | #17120F | Page background | |
| surface | #FFFFFF | #211A16 | Cards, sheets, panels | |
| line | #E6DCD5 | #3A2F29 | Dividers, borders | |
| fg | #2B1810 | #F5EDE7 | Body text, titles | 15.5 / 16.1 |
| muted | #6B5A50 | #B8A89E | Secondary text | 6.0 / 8.1 |
| accent | #B4532A | #E07A50 | Node dots, active links, toggles (shapes only) | |
| accent-strong | #9A4320 | #E07A50 | Primary button fill | |
| on-accent | #FFFFFF | #17120F | Text on accent-strong | 6.6 / 6.3 |
| accent-text | #9A4320 | #F2A47E | Links, active tab | 6.0 / 9.2 |
| ok | #3F7350 | #8CC0A3 | Connected, allowed by the firewall | 5.1 / 9.0 |
| danger | #A8322A | #F0918A | Blocked by the firewall, errors | 6.1 / 8.1 |

## Fonts

Archivo for headings and Inter for body text. The wordmark is Inter Display Bold, already outlined. All are under the SIL Open Font License; ship them as local `woff2` files in the app rather than loading them from a font service.

## Rules

- Clear space around the icon is at least a quarter of its width.
- Smallest sizes: icon 16 px (use the favicon files at 32 px and below), lockup 120 px wide.
- The Z always has four nodes, one at each corner. Don't add nodes, curve the links or animate the logo file.
- Keep it in terracotta and cream (or one colour). Never use Tailscale's dots or colours with it.
- In text, write "ZTNET" in capitals.
- Use the files as they are: no stretching, rotating, outlines, shadows or gradients.
- On dark backgrounds use the on-dark icon and the `-white` lockup and wordmark.

## Trademark

The ZTNET logo™ is a trademark of this project. The repository's license does not cover it or the image files in this folder, and nobody may use them for another project. See [TRADEMARKS.md](../../TRADEMARKS.md).
