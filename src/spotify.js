// Runs in Spotify's own page, which stays hidden behind NightRust's interface. It answers the same
// messages as player.html: it opens Spotify's pages to read songs from them, and presses Spotify's
// own buttons to play. Adverts are left alone; the next song waits for them.
(() => {
  if (window !== window.top || location.hostname !== 'open.spotify.com' || !window.chrome?.webview) return;
  const send = m => chrome.webview.postMessage(m);
  // Nobody sees this page, and drawing it takes memory. See-through, its words can still be read.
  const hide = () => {
    if (!document.documentElement) return setTimeout(hide, 5);
    const s = document.createElement('style');
    s.textContent = 'html { opacity: 0 !important } *, *::before, *::after { animation: none !important;'
      + ' transition: none !important; will-change: auto !important; filter: none !important; backdrop-filter: none !important }';
    document.documentElement.append(s);
  };
  hide();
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
  const seconds = s => /^\d+(:\d\d)+$/.test(s ?? '') ? s.split(':').reduce((a, b) => a * 60 + +b, 0) : 0;
  const lines = e => (e.innerText ?? '').split('\n').map(s => s.trim()).filter(Boolean);
  const path = a => new URL(a.href, location.href).pathname.replace(/^\/intl-[^/]+/, '');
  const link = (e, kind) => [...e.querySelectorAll('a[href]')].find(a => path(a).startsWith(`/${kind}/`));
  const image = e => e?.querySelector('img[src*="scdn.co"], img[src*="spotifycdn.com"]')?.src ?? '';

  // ---- the sound itself ----
  const sounds = new Set();
  const play = HTMLMediaElement.prototype.play;
  HTMLMediaElement.prototype.play = function () { sounds.add(this); return play.apply(this, arguments); };
  let moved = 0, before = new Map();
  const sounding = () => {
    for (const el of sounds) {
      if (el.loop) continue;
      if (el.currentTime !== before.get(el)) { before.set(el, el.currentTime); if (!el.paused) moved = performance.now(); }
    }
    return performance.now() - moved < 1500;
  };

  // ---- reading pages ----
  const row = (e, page = {}) => {
    const a = link(e, 'track');
    if (!a) return null;
    const artists = [...e.querySelectorAll('a[href]')].filter(x => path(x).startsWith('/artist/')).map(x => x.innerText.trim()), by = link(e, 'artist');
    return {
      by: by ? path(by) : '',
      id: path(a).split('/')[2], title: a.innerText.trim(), artist: [...new Set(artists)].join(', ') || page.artist || '',
      album: link(e, 'album')?.innerText.trim() || page.album || '', duration: seconds(lines(e).findLast(seconds)), art: image(e) || page.art || '',
    };
  };
  const LISTS = ['playlist', 'album', 'artist'];
  const card = e => {
    const a = LISTS.map(k => link(e, k)).find(Boolean) ?? (e.matches('a[href]') && LISTS.some(k => path(e).startsWith(`/${k}/`)) ? e : null);
    if (!a) return null;
    const song = decodeURIComponent(a.href).match(/highlight=spotify:track:(\w+)/)?.[1];
    const [title = '', ...rest] = lines(e);
    const base = { title, artist: rest.join(' ').replace(/^By /, ''), art: image(e) };
    return title ? song ? { id: song, ...base } : { list: path(a), ...base } : null;
  };
  const once = list => [...new Map(list.filter(Boolean).map(i => [i.id ?? i.list, i])).values()];
  // Cards sit in shelves; each picture's nearest box holding both picture and link is one card.
  const cards = box => once([...box.querySelectorAll('[data-testid="card-image"], [data-testid$="-card"], [data-encore-id="card"]')].map(e => {
    while (e && e !== box && !card(e)) e = e.parentElement;
    return e && e !== box ? card(e) : null;
  }));
  const go = async (to, ready, ms) => {
    if (location.pathname.replace(/^\/intl-[^/]+/, '') !== to) {
      const old = document.querySelector('main')?.firstElementChild;
      history.pushState({}, '', to);
      dispatchEvent(new PopStateEvent('popstate', { state: {} }));
      await until(() => document.querySelector('main')?.firstElementChild !== old, 1500);
    }
    const r = await until(ready, ms);
    if (!r) throw new Error("Spotify's page did not open");
    return r;
  };
  // Only the rows on screen exist, so long lists are read while scrolling through them.
  const rows = async (from, page, most) => {
    const found = new Map(), grid = from.querySelector('[role="grid"]') ?? from;
    const total = Math.min(most, (+grid.getAttribute('aria-rowcount') || 1) - 1 || most);
    for (let idle = 0; found.size < total && idle < 6;) {
      const had = found.size, now = all('tracklist-row', grid);
      for (const e of now) { const r = row(e, page); if (r) found.set(r.id, r); }
      idle = found.size > had ? 0 : idle + 1;
      if (found.size < total) { now.at(-1)?.scrollIntoView({ block: 'start' }); await sleep(120); }
    }
    return [...found.values()].slice(0, most);
  };
  const shelves = box => all('component-shelf', box).map(s => ({
    title: s.getAttribute('aria-label') || s.querySelector('h2')?.innerText || '', items: cards(s),
  })).filter(s => s.items.length);
  const main = () => document.querySelector('main') ?? document;
  const signedIn = () => !by('login-button');

  const wanted = {
    home: async () => {
      // Right after starting, the songs can come long after the login button.
      await go('/', () => by('component-shelf', main()), 40000);
      await sleep(400);
      return { shelves: shelves(main()) };
    },
    library: async () => {
      const found = [];
      for (const e of document.querySelectorAll('[aria-labelledby*="spotify:"], [id^="listrow-title-spotify:"]')) {
        const m = `${e.getAttribute('aria-labelledby') ?? ''} ${e.id}`.match(/spotify:(playlist|album|artist):(\w+)/);
        const box = e.closest('[role="listitem"], [role="row"], li') ?? e, [title, ...rest] = lines(box);
        if (m && title) found.push({ list: `/${m[1]}/${m[2]}`, title, artist: rest.filter(s => s !== '•').join(' '), art: image(box) });
      }
      return { shelves: [{ title: 'Your library', items: [{ list: '/collection/tracks', title: 'Liked Songs', artist: 'Playlist', art: '' }, ...once(found)] }] };
    },
    list: async to => {
      await go(to, () => by('tracklist-row', main()));
      const art = image(main()), title = main().querySelector('h1')?.innerText.trim() ?? '';
      const by1 = link(main(), 'artist')?.innerText.trim() ?? '';
      const page = to.startsWith('/album/') ? { artist: by1, album: title, art } : { art };
      const songs = await rows(main(), page, 200);
      return { title, artist: to.startsWith('/album/') ? by1 : '', art, shelves: [{ title: '', items: songs }, ...(to.startsWith('/artist/') ? shelves(main()) : [])] };
    },
    search: async query => {
      const at = `/search/${encodeURIComponent(query)}`;
      await go(`${at}/tracks`, () => by('tracklist-row', main()));
      const songs = await rows(main(), {}, 20);
      const more = async kind => { try { return await go(`${at}/${kind}`, () => { const c = cards(main()); return c.length && c; }); } catch { return []; } };
      const lists = await more('playlists'), albums = await more('albums'), artists = await more('artists');
      return { shelves: [
        { title: 'Songs', items: songs }, { title: 'Libraries', items: lists },
        { title: 'Artists and albums', items: [...artists.slice(0, 6), ...albums.slice(0, 14)] },
      ].filter(s => s.items.length) };
    },
    artist: async id => {
      await go(`/track/${id}`, () => by('action-bar', main()));
      const a = await until(() => link(main(), 'artist'), 4000);
      if (!a) throw new Error('This song has no artist page');
      return wanted.list(path(a));
    },
    save: async id => {
      if (!signedIn()) throw new Error('Sign in to Spotify to add songs to Liked Songs');
      await go(`/track/${id}`, () => by('action-bar', main()));
      const button = () => by('add-button', by('action-bar', main()) ?? document.createElement('i'));
      const b = await until(button, 4000);
      if (!b) throw new Error("Spotify's page has no button to add this song");
      // On a song already there, the button opens a menu instead.
      if (b.getAttribute('aria-checked') === 'true') return {};
      b.click();
      if (!await until(() => button()?.getAttribute('aria-checked') === 'true', 5000)) throw new Error('Spotify did not add the song');
      return {};
    },
    radio: async id => {
      await go(`/track/${id}`, () => by('action-bar', main()));
      await until(() => by('tracklist-row', main()), 3000);
      const songs = all('tracklist-row', main()).map(e => row(e)), artist = link(main(), 'artist');
      if (songs.length < 5 && artist) {
        await go(path(artist), () => by('tracklist-row', main())).catch(() => {});
        songs.push(...all('tracklist-row', main()).map(e => row(e)));
      }
      return { shelves: [{ title: '', items: once(songs) }] };
    },
  };

  // ---- playing ----
  const bar = () => by('now-playing-bar') ?? document;
  const showing = () => {
    const w = by('now-playing-widget');
    return w ? [by('context-item-info-title', w)?.innerText, by('context-item-info-artist', w)?.innerText].join('\n') : '';
  };
  const advert = () => !!by('ad-link') || !!by('context-item-info-ad-title') || /^\/?ad\b/i.test(new URL(by('now-playing-widget')?.querySelector('a')?.href ?? location.origin).hostname.split('.')[0]);
  const press = id => { const b = by(id, bar()); b?.click(); return !!b; };
  const paused = () => ![...sounds].some(el => !el.loop && !el.paused && !el.ended);
  const slide = (id, part) => {
    const s = by(id, bar())?.querySelector('input[type="range"]');
    if (!s) return;
    const to = +s.min + (+s.max - +s.min) * part;
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set.call(s, String(to));
    for (const e of ['input', 'change']) s.dispatchEvent(new Event(e, { bubbles: true }));
  };
  let now = null, volume = 100; // now = {id, label, state}
  const length = () => seconds(by('playback-duration', bar())?.innerText.replace('-', ''));
  const load = async m => {
    const mine = now = { id: m.id, label: null };
    const b = await go(`/track/${m.id}`, () => by('play-button', by('action-bar', main()) ?? document.createElement('i')));
    if (now !== mine) return;
    if (!m.play) return;
    if (mine.off) { now = null; return; }
    if (!signedIn()) return send({ type: 'error', code: 1000 });
    const was = showing(), stopped = paused();
    b.click();
    mine.clicked = true;
    const began = await until(() => now !== mine || (sounding() && !advert() && (showing() !== was || stopped)), 12000);
    if (now !== mine) return;
    if (mine.off && !advert()) { now = null; if (!paused()) press('control-button-playpause'); return; }
    if (!began && !advert()) { now = null; return send({ type: 'error', code: 1001 }); }
    await until(() => now !== mine || !advert(), 180000);
    if (now !== mine) return;
    if (mine.off) { now = null; if (!paused()) press('control-button-playpause'); return; }
    mine.clicked = false;
    mine.label = showing();
    slide('volume-bar', volume / 100);
    if (m.at > 1) slide('playback-progressbar', m.at / (length() || 1e9));
  };
  let last = '';
  setInterval(() => {
    const moving = sounding();
    if (!now) return;
    let state = 3, at = 0;
    if (now.label !== null && !advert()) {
      // A page just opened names the song only some seconds after it can be heard.
      if (!now.label) now.label = showing();
      // Spotify went on to a song of its own choosing: ours has ended.
      if (showing() && showing() !== now.label) { const id = now.id; now = null; if (!paused()) press('control-button-playpause'); return send({ type: 'state', state: 0, id, at: 0, length: 0 }); }
      state = moving ? 1 : paused() ? 2 : 3;
      at = seconds(by('playback-position', bar())?.innerText);
    }
    const key = [now.id, state, at].join();
    if (key !== last) { last = key; send({ type: 'state', state, id: now.id, at, length: length() }); }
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
      case 'play': if (paused()) press('control-button-playpause'); break;
      case 'pause':
        // A song still on its way is given up; Play asks for it again.
        for (let i = waiting.length; i--;) if (waiting[i].do === 'load') waiting.splice(i, 1);
        if (now && now.label === null) now.off = true;
        if (!paused() && !(now?.clicked && !advert())) press('control-button-playpause'); break;
      case 'seek': if (length()) slide('playback-progressbar', m.at / length()); break;
      case 'volume': volume = m.to; slide('volume-bar', volume / 100); break;
    }
  });
  const shown = () => by('component-shelf') || by('login-button') || by('now-playing-bar');
  (async () => {
    if (!await until(shown, 20000)) {
      send({ type: 'offline' });
      // On a slow connection it still comes, only later.
      if (!await until(shown, 180000)) return;
    }
    send({ type: 'ready', signed_in: signedIn() });
  })();
})();
