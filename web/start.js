// Starts the Rust app. Everything else is in the .wasm file.
import init from "./nda_app.js";

init().catch((error) => {
  console.error(error);
  const note = document.getElementById("loading");
  if (note) {
    note.className = "note bad";
    note.textContent =
      "The app could not start. Please reload the page. If this happens again, update your browser or try another one.";
  }
});
