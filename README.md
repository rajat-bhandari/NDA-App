# NDA Maker

A web app, written in Rust, that makes a short mutual non-disclosure agreement. It runs entirely in the visitor's browser. There is no server, and nothing typed or uploaded leaves the device.

- Leave the form empty to download a blank PDF that both parties can fill in later.
- Fill in both parties' details to download the final PDF, which has no fields left to edit (PDF/A-2u).
- "Open a filled-in form" turns a blank form that was filled in with a PDF reader into the final PDF.

## Put it on GitHub Pages

The ready site is in the `docs` folder, so nothing needs to be built.

1. Unzip the download on your computer.
2. On GitHub, create a new repository. Make it **Public**: a free GitHub account can only use Pages with public repositories. The code and the NDA wording will then be visible to everyone, but never what people enter.
3. On the repository page, choose **uploading an existing file**. Open the unzipped `nda-app` folder and drag everything inside it, including the `docs` folder, into the browser window. Then choose **Commit changes**.
4. Open **Settings**, then **Pages**.
5. Under "Build and deployment", set Source to **Deploy from a branch**, Branch to **main** and the folder to **/docs**. Choose **Save**.
6. After up to ten minutes, the same page shows your address: `https://YOUR-NAME.github.io/YOUR-REPOSITORY/`.

Opening `docs/index.html` by double-clicking does not work, because browsers only run this kind of app from a web address.

## Change the NDA wording

The text is in `src/nda.rs`. After a change, rebuild the site in one of two ways:

- **On GitHub:** set Settings > Pages > Source to **GitHub Actions**, then run "Build and publish" under **Actions**. This needs the `.github` folder, which some computers hide when you unzip.
- **On your computer:** install [Rust](https://rustup.rs), then run the commands below and upload the new `docs` folder.

```
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.131 --locked
cargo test
sh build.sh
```

## Good to know

- A PDF reader decides how it saves a form. The filled blank form therefore stays editable until it is opened in this app and downloaded again.
- Text prints in Latin, Greek and Cyrillic letters with accents. The app asks for other scripts to be written in Latin letters.
- The agreement names no governing law, region or country. If a dispute arises, the applicable law has to be settled then. Have the wording checked for the places where you will use it.
- The PDFs use the Liberation Serif fonts, whose licence is in `docs/font-licence.txt`.
