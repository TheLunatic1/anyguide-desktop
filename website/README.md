# AnyGuide website

A single page, built with React and Vite into plain static files.

```powershell
cd website
npm ci
npm run dev      # work on it, at http://localhost:5173
npm run build    # the finished site, in dist/
npm run preview  # look at the finished site
```

You need Node.js 22.12 or newer.

## What updates itself

- **The newest version, its date and the download links** come from GitHub Releases when someone opens the page. The browser keeps the answer for 30 minutes, for all its tabs, because GitHub allows only 60 questions an hour from one internet connection. After you publish a release, nothing here needs to change. Files must end in `-setup.msi` and `-portable.exe`, as the release workflow names them. They appear in the download window, which opens with the visitor's own system first. A link to the site that ends in `#download` opens it too. If GitHub does not answer, the page uses the last answer, up to a day old. Without one, the window offers the files of the version in `Cargo.toml`.
- **The version shown before there is a release** comes from `Cargo.toml`.
- Stars and the date of the last change come from GitHub too.

## What to change by hand

- Words and facts: `src/content.ts` and `src/App.tsx`. They follow the main README and `docs/MCP.md`.
- Pictures of the app: `public/shots/`. Take them with made-up settings, so that nothing private shows.
- The picture for shared links: `public/og.png`, 1200 by 630.

## Putting it online

`render.yaml` in the main folder describes a free static site on [Render](https://render.com).

1. On Render, choose **New**, then **Blueprint**, and pick this repository.
2. In the new site's settings, add your domain under **Custom Domains**, then add the DNS record that Render shows.
3. If the address is not the one in `render.yaml`, change `SITE_URL` there. It is used for shared links and search engines.

Every push to `main` that changes the website or the app's version puts it online again.
