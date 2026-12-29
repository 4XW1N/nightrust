// Runs in Spotify's own mobile page, which stays hidden behind NightRust's interface. It answers the
// same messages as player.html: it opens Spotify's pages to read songs from them, and presses
// Spotify's own buttons to play. Adverts are left alone; the next song waits for them.
// (The Windows app uses ../../src/spotify.js, made for Spotify's desktop page. That page never starts a song in Android's WebView.)
(() => {
  if (window !== window.top || location.hostname !== 'open.spotify.com' || !window.chrome?.webview) return;
  const send = m => chrome.webview.postMessage(m);
  const sleep = ms => new Promise(r => setTimeout(r, ms));
  const by = (id, from = document) => from.querySelector(`[data-testid="${id}"]`);
  const all = (id, from = document) => [...from.querySelectorAll(`[data-testid="${id}"]`)];
  const until = async (test, ms = 9000) => {
    for (const end = performance.now() + ms; performance.now() < end; await sleep(60)) {
      const r = test();
      if (r) return r;
    }
    return null;
  };
  const text = e => e?.textContent.trim() ?? '';
  const path = a => new URL(a.href, location.href).pathname.replace(/^\/intl-[^/]+/, '');
  const image = e => e?.querySelector('img[src*="scdn.co"], img[src*="spotifycdn.com"]')?.src ?? '';
  const once = list => [...new Map(list.filter(Boolean).map(i => [i.id ?? i.list, i])).values()];
  const main = () => document.getElementById('main') ?? document.body;

  // ---- the sound itself ----
  let sound = null, moved = 0, before = -1, volume = 100;
  const play = HTMLMediaElement.prototype.play;
  HTMLMediaElement.prototype.play = function () {
    if (!this.loop) { sound = this; this.volume = volume / 100; }
    return play.apply(this, arguments);
  };
  const paused = () => !sound || sound.paused || sound.ended;
  const sounding = () => {
    if (sound && sound.currentTime !== before) { before = sound.currentTime; if (!sound.paused) moved = performance.now(); }
    return performance.now() - moved < 1500;
  };
  const length = () => sound && isFinite(sound.duration) ? sound.duration : 0;

  // ---- reading pages ----
  // A song in a list or an album links to the song and its artists. An artist's page has only an id
  // with the song's address, and a track page puts title and artists in one link.
  const row = (e, page = {}) => {
    const a = [...e.querySelectorAll('a[href]')].find(x => path(x).startsWith('/track/'));
    const id = a ? path(a).split('/')[2] : [e, ...e.querySelectorAll('[id]')].map(x => x.id.match(/spotify:track:(\w{22})/)?.[1]).find(Boolean);
    if (!id) return null;
    const words = a ? [...a.querySelectorAll('[data-encore-id="text"]')].map(text).filter(Boolean) : [];
    const artists = [...e.querySelectorAll('a[href]')].filter(x => path(x).startsWith('/artist/')).map(text).filter(Boolean);
    const by = [...e.querySelectorAll('a[href]')].map(path).find(p => p.startsWith('/artist/')) ?? '';
    return {
      by, id, title: e.getAttribute('aria-label') || words[0] || text(a), artist: [...new Set(artists)].join(', ') || words[1]?.replaceAll(' | ', ', ') || page.artist || '',
      album: page.album || '', duration: 0, art: image(e) || page.art || '',
    };
  };
  const songs = (box, page) => once(all('track-row', box).map(e => row(e, page)));
  // Cards and search results have no links, only the address of what they open in an id.
  const card = (e, kind) => {
    const hint = e.querySelector('[id^="onClickHint"]')?.id ?? '', a = [...e.querySelectorAll('a[href]')].map(path).find(p => /^\/(playlist|album|artist)\/\w+/.test(p));
    const [, k, id] = hint.match(/spotify:(playlist|album|artist|track):(\w{22})/) ?? a?.match(/^\/(\w+)\/(\w+)/) ?? [null, kind, hint.match(/^onClickHint(\w{22})$/)?.[1]];
    const name = e.querySelector('[data-encore-id="listRowTitle"]'), title = text(name) || e.getAttribute('aria-label') || '';
    if (!k || !id || !title) return null;
    const about = [...e.querySelectorAll('[data-encore-id="text"]')].filter(x => !name?.contains(x)).map(text).filter(Boolean).join(' ');
    // "Song • Artist | Artist", in any language.
    const artist = about.split(' • ').slice(kind ? 1 : 0).join(' • ').replaceAll(' | ', ', ') || (kind ? '' : about);
    return k === 'track' || k === 'song' ? { id, title, artist, album: '', duration: 0, art: image(e) } : { list: `/${k}/${id}`, title, artist, art: image(e) };
  };
  const cards = box => once([...box.querySelectorAll('[role="group"][data-encore-id="card"]')].map(e => card(e)));
  const shelves = box => all('carousel-mwp', box).map(s => ({ title: text(s.parentElement.querySelector('h2')), items: cards(s) })).filter(s => s.items.length);
  const go = async (to, ready, ms) => {
    if (decodeURIComponent(location.pathname.replace(/^\/intl-[^/]+/, '')) !== decodeURIComponent(to)) {
      // What the old page showed must not be taken for the new one.
      const old = new Set(main().querySelectorAll('h1, [data-testid="track-row"], [data-encore-id="listRow"]'));
      // Spotify starts a song as soon as its page opens, which collides with our own start and leaves the
      // song stuck at 0:00. This is the mark Spotify itself leaves to say that has been done.
      history.pushState({}, '', to.startsWith('/track/') ? `${to}?autoplay_ok=1` : to);
      dispatchEvent(new PopStateEvent('popstate', { state: {} }));
      await until(() => ![...old].some(e => e.isConnected), 2500);
    }
    const r = await until(ready, ms);
    if (!r) throw new Error("Spotify's page did not open");
    return r;
  };
  const results = () => [...main().querySelectorAll('[data-encore-id="listRow"]')];

  const wanted = {
    home: async () => {
      await go('/', () => by('carousel-mwp', main()), 40000);
      await sleep(400);
      return { shelves: shelves(main()) };
    },
    // Spotify shows saved playlists only in its own app.
    library: async () => ({ shelves: [{ title: 'Your library', items: [{ list: '/collection/tracks', title: 'Liked Songs', artist: 'Playlist', art: '' }] }] }),
    list: async to => {
      const empty = () => to === '/collection/tracks' && !!main().querySelector('h1, h2');
      await go(to, () => by('track-row', main()), empty() ? 4000 : 9000).catch(e => { if (!empty()) throw e; });
      const title = text(main().querySelector('h1')), art = image(by('entity-image', main())?.parentElement) || image(main());
      const owner = to.startsWith('/album/') ? text([...main().querySelectorAll('a[href]')].find(a => path(a).startsWith('/artist/'))) : '';
      const page = to.startsWith('/album/') ? { artist: owner, album: title, art } : to.startsWith('/artist/') ? { artist: title, art } : { art };
      // Longer lists grow when their end comes into view.
      let found = songs(main(), page);
      for (let idle = 0; found.length >= 20 && found.length < 200 && idle < 8;) {
        all('track-row', main()).at(-1)?.scrollIntoView({ block: 'start' });
        await sleep(150);
        const more = once([...found, ...songs(main(), page)]);
        idle = more.length > found.length ? 0 : idle + 1;
        found = more;
      }
      return { title, artist: owner, art, shelves: [{ title: '', items: found.slice(0, 200) }, ...(to.startsWith('/artist/') ? shelves(main()) : [])] };
    },
    search: async query => {
      const find = async kind => {
        try {
          await go(`/search/${kind}/${encodeURIComponent(query)}`, () => results().some(e => card(e, kind)));
          return once(results().map(e => card(e, kind)));
        } catch { return []; }
      };
      const found = await find('song');
      const lists = await find('playlist'), albums = await find('album'), artists = await find('artist');
      if (![found, lists, albums, artists].some(l => l.length)) throw new Error("Spotify's page did not open");
      return { shelves: [
        { title: 'Songs', items: found.slice(0, 20) }, { title: 'Libraries', items: lists.slice(0, 20) },
        { title: 'Artists and albums', items: [...artists.slice(0, 6), ...albums.slice(0, 14)] },
      ].filter(s => s.items.length) };
    },
    artist: async id => {
      await go(`/track/${id}`, () => by('track-view'));
      const a = await until(() => [...main().querySelectorAll('a[href]')].find(a => path(a).startsWith('/artist/')), 4000);
      if (!a) throw new Error('This song has no artist page');
      return wanted.list(path(a));
    },
    save: async id => {
      if (!signedIn()) throw new Error('Sign in to Spotify to add songs to Liked Songs');
      await go(`/track/${id}`, () => by('track-view'));
      const button = () => by('add-button', main());
      const b = await until(button, 4000);
      if (!b) throw new Error("Spotify's page has no button to add this song");
      // On a song already there, the button opens a menu instead.
      if (b.getAttribute('aria-checked') === 'true') return {};
      b.click();
      if (!await until(() => button()?.getAttribute('aria-checked') === 'true', 5000)) throw new Error('Spotify did not add the song');
      return {};
    },
    radio: async id => {
      await go(`/track/${id}`, () => by('track-view', main()));
      await until(() => by('track-row', main()) || by('track-internal-link-recommender', main()), 3000);
      const near = () => once([...main().querySelectorAll('a[href]')].filter(a => path(a).startsWith('/track/')).map(a => row(a.closest('[role="group"]') ?? a.parentElement)));
      let found = near();
      const artist = [...main().querySelectorAll('a[href]')].find(a => path(a).startsWith('/artist/'));
      if (found.length < 5 && artist) {
        await go(path(artist), () => by('track-row', main())).catch(() => {});
        found = once([...found, ...songs(main(), { artist: text(main().querySelector('h1')) })]);
      }
      return { shelves: [{ title: '', items: found }] };
    },
  };

  // ---- playing ----
  const bar = () => by('floating-now-playing-bar');
  const showing = () => [...bar()?.querySelectorAll('span') ?? []].map(text).filter(Boolean);
  const label = () => showing().slice(0, 2).join('\n');
  // Only the home page tells: it has settings for a member and a download button for a guest.
  let member = null;
  const signedIn = () => {
    if (location.pathname.replace(/^\/intl-[^/]+/, '').length < 2) {
      if (by('settings-container')) member = true;
      else if (by('download-button') || by('login-button')) member = false;
    }
    return member ?? true;
  };
  // The bar's last button plays and pauses.
  const toggle = () => [...bar()?.querySelectorAll('button') ?? []].at(-1)?.click();
  // The button only toggles, so it is not pressed again before the first press has taken effect.
  let halted = -1e9;
  const halt = () => {
    if (paused() || performance.now() - halted < 700) return;
    halted = performance.now();
    toggle();
  };
  const resume = () => { halted = -1e9; if (paused()) toggle(); };
  let now = null; // {id, title, label}
  let latest = null; // the id of the song that last started
  // Something short that is not the song asked for.
  const advert = () => !!sound && !paused() && length() > 0 && length() < 62 && showing()[0] !== now?.title;
  const load = async m => {
    const mine = now = { id: m.id, title: null, label: null };
    const button = () => by('track-view') && by('play-button', by('entity-play-button') ?? main());
    const says = () => button()?.getAttribute('aria-label');
    const b = await go(`/track/${m.id}`, button);
    if (now !== mine || !m.play) return;
    if (mine.off) { now = null; return; }
    if (!signedIn()) return send({ type: 'error', code: 1000 });
    mine.title = text(main().querySelector('h1'));
    const was = label(), before = length(), stopped = paused(), same = !!mine.title && showing()[0] === mine.title && (latest ?? m.id) === m.id;
    // For the song already there, Spotify's button would pause it.
    const idle = !same || stopped ? says() : null;
    if (!same || stopped) b.click();
    mine.clicked = true;
    // Between two songs the bar is empty for a moment, and the old song sounds until the new one is there.
    const ours = () => sounding() && !paused() && !advert() && !!label() && (same || label() !== was || (length() > 0 && length() !== before) || (stopped && showing()[0] === mine.title));
    const began = await until(() => now !== mine || ours(), 15000);
    if (now !== mine) return;
    if (mine.off && !advert()) { now = null; halt(); return; }
    if (!began && !advert()) { now = null; return send({ type: 'error', code: 1001 }); }
    if (!began && !await until(() => now !== mine || ours(), 180000)) { now = null; return send({ type: 'error', code: 1001 }); }
    if (now !== mine) return;
    if (mine.off) { now = null; halt(); return; }
    // The bar can still name the song before for a while. Spotify's own choice can also push ours out just
    // after it began: the track page's button then offers to play again, and ours is started once more.
    for (let tries = 0, took = false; tries < 3; tries++, took = false) {
      const lost = () => {
        if (!idle || says() !== idle) { took ||= !!says(); return false; }
        return took && sounding() && !paused() && !advert();
      };
      await until(() => now !== mine || mine.off || !mine.title || lost() || showing()[0] === mine.title, 4000);
      if (now !== mine || mine.off || !mine.title || !idle || says() !== idle || !sounding() || paused() || advert()) break;
      if (tries === 2) { now = null; halt(); return send({ type: 'error', code: 1001 }); }
      button()?.click();
      await until(() => now !== mine || mine.off || says() !== idle, 3000);
    }
    if (now !== mine) return;
    if (mine.off) { now = null; halt(); return; }
    mine.clicked = false;
    mine.label = label();
    latest = m.id;
    if (m.at > 1 || same) sound.currentTime = m.at > 1 ? m.at : 0;
  };
  let last = '';
  setInterval(() => {
    const moving = sounding();
    // Whatever sounds without having been asked for is Spotify's own choice, often begun a moment after
    // our song ended. NightRust would still show the old song, so it must not play on.
    if (!now?.clicked && (now?.label ?? null) === null && !advert()) halt();
    if (!now) return;
    let state = 3, at = 0;
    if (now.label !== null) {
      // Spotify went on to something of its own choosing: ours has ended.
      if (label() && label() !== now.label) {
        const id = now.id, ad = advert();
        now = null;
        if (!ad) halt();
        return send({ type: 'state', state: 0, id, at: 0, length: 0 });
      }
      state = moving && !paused() ? 1 : paused() ? 2 : 3;
      at = Math.floor(sound?.currentTime ?? 0);
    }
    const key = [now.id, state, at].join();
    if (key !== last) { last = key; send({ type: 'state', state, id: now.id, at: state === 3 ? at : sound.currentTime, length: length() }); }
  }, 100);

  // One thing at a time, as they share the page. Songs go before lists.
  const waiting = [];
  let busy = false;
  const next = async () => {
    if (busy) return;
    busy = true;
    for (let m; (m = waiting.shift());) {
      try {
        if (m.do === 'load') await load(m);
        else send({ type: 'page', n: m.n, page: await wanted[m.what](m.arg) });
      } catch (e) {
        send(m.do === 'load' ? { type: 'error', code: 1001 } : { type: 'failed', n: m.n, why: String(e.message ?? e) });
      }
    }
    busy = false;
  };
  chrome.webview.addEventListener('message', ({ data: m }) => {
    switch (m.do) {
      case 'load':
        for (let i = waiting.length; i--;) if (waiting[i].do === 'load') waiting.splice(i, 1);
        now = null;
        waiting.unshift(m); next(); break;
      case 'get': waiting.push(m); next(); break;
      case 'play': resume(); break;
      case 'pause':
        // A song still on its way is given up; Play asks for it again.
        for (let i = waiting.length; i--;) if (waiting[i].do === 'load') waiting.splice(i, 1);
        if (now && now.label === null) now.off = true;
        if (!(now?.clicked && !advert())) halt(); break;
      case 'seek': if (length()) sound.currentTime = Math.min(m.at, length() - 0.5); break;
      case 'volume': volume = m.to; if (sound) sound.volume = volume / 100; break;
    }
  });
  const shown = () => by('settings-container') || by('download-button') || by('login-button') || by('floating-now-playing-bar');
  (async () => {
    if (!await until(shown, 20000)) {
      send({ type: 'offline' });
      // On a slow connection it still comes, only later.
      if (!await until(shown, 180000)) return;
    }
    send({ type: 'ready', signed_in: signedIn() });
  })();
})();
