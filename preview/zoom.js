// Use Tinymist's document zoom. Browser zoom alone makes its fit-to-width
// layout narrower and does not reliably change the displayed page scale.
(direction => {
  const target = document.querySelector("#typst-container-main") || document.body;
  if (!target) return;
  target.dispatchEvent(new KeyboardEvent("keydown", {
    bubbles: true, cancelable: true, ctrlKey: true,
    key: direction > 0 ? "=" : "-"
  }));
})
