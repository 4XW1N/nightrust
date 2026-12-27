// Runs in Spotify's page. Windows keeps saying "playing" while the sound is stuck, so this tells
// NightRust whether the sound really moves on. It changes nothing on the page.
(() => {
  if (window !== window.top || location.hostname !== 'open.spotify.com' || !window.chrome?.webview) return;
  const STILL = 1500;
  const seen = new Map(); // player -> where it was, and when it last moved
  let told = null;
  const tell = still => { if (still !== told) { told = still; chrome.webview.postMessage({ still }); } };
  tell(false);
  const play = HTMLMediaElement.prototype.play;
  HTMLMediaElement.prototype.play = function () {
    seen.set(this, { at: this.currentTime, moved: performance.now() });
    // Starting gets the benefit of the doubt until it has had time to move. Looped clips are pictures.
    if (!this.loop) tell(false);
    return play.apply(this, arguments);
  };
  setInterval(() => {
    const now = performance.now();
    let sound = false, moving = false;
    for (const [el, was] of seen) {
      if (el.loop) continue;
      if (el.ended || (!el.src && !el.srcObject && !el.currentSrc)) { seen.delete(el); continue; }
      sound = true;
      if (el.currentTime !== was.at) { was.at = el.currentTime; was.moved = now; }
      if (now - was.moved < STILL) moving = true;
    }
    tell(sound && !moving);
  }, 250);
})();
