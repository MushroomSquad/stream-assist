(() => {
  const params = new URLSearchParams(location.search);
  const part = ['now', 'queue'].includes(params.get('part')) ? params.get('part') : 'all';
  const value = Number.parseFloat(params.get('scale'));
  const scale = Number.isFinite(value) ? Math.min(4, Math.max(0.5, value)) : 1;
  document.documentElement.dataset.part = part;
  document.documentElement.style.zoom = String(scale);
  const listeners = new Map();
  const reduced = () => typeof matchMedia === 'function' && matchMedia('(prefers-reduced-motion: reduce)').matches;
  const hiding = new WeakMap(), progresses = new WeakMap();
  function replay(element, className) {
    if (!element) return;
    element.classList.remove(className);
    void element.offsetWidth;
    element.classList.add(className);
  }
  function show(element, visible) {
    if (visible) {
      hiding.get(element)?.();
      element.classList.remove('sa-leaving');
      element.hidden = false;
      return;
    }
    if (element.hidden || hiding.has(element)) return;
    if (reduced()) { element.hidden = true; return; }
    let timer;
    const cancel = () => {
      clearTimeout(timer);
      element.removeEventListener('animationend', end);
      hiding.delete(element);
    };
    const finish = () => {
      if (hiding.get(element) !== cancel) return;
      cancel();
      element.hidden = true;
      element.classList.remove('sa-leaving');
    };
    const end = event => { if (event.target === element) finish(); };
    hiding.set(element, cancel);
    element.classList.add('sa-leaving');
    if (getComputedStyle(element).animationName === 'none') { finish(); return; }
    element.addEventListener('animationend', end);
    timer = setTimeout(finish, 400);
  }
  function progress(element, percent, trackId) {
    const p = Number.isFinite(percent) ? Math.min(100, Math.max(0, percent)) : 0;
    const previous = progresses.get(element);
    if (!previous || previous.trackId !== trackId || p < previous.percent) {
      element.style.transition = 'none';
      element.style.width = p + '%';
      void element.offsetWidth;
      element.style.transition = '';
    } else element.style.width = p + '%';
    progresses.set(element, { percent: p, trackId });
  }
  function list(container, items, keyOf, build) {
    const children = Array.from(container.children);
    const old = new Map(children.map(node => [node.dataset.key, { node, top: node.offsetTop }]));
    const nodes = items.map((item, index) => {
      const fresh = build(item, index), key = String(keyOf(item));
      fresh.dataset.key = key;
      fresh.style.setProperty('--i', Math.min(index, 4));
      const previous = old.get(key);
      if (previous) {
        const node = previous.node, entering = node.classList.contains('sa-enter');
        if (node.textContent !== fresh.textContent) node.replaceChildren(...fresh.childNodes);
        node.className = fresh.className + (entering ? ' sa-enter' : '');
        node.style.setProperty('--i', Math.min(index, 4));
        return node;
      }
      if (!reduced()) {
        fresh.classList.add('sa-enter');
        let timer;
        const finish = () => {
          clearTimeout(timer);
          fresh.removeEventListener('animationend', end);
          fresh.classList.remove('sa-enter');
        };
        const end = event => { if (event.target === fresh) finish(); };
        fresh.addEventListener('animationend', end);
        timer = setTimeout(finish, 1500);
      }
      return fresh;
    });
    const retained = new Set(nodes);
    for (const node of children) if (!retained.has(node)) node.remove();
    // ponytail: naive in-order placement may move extra nodes on reorders; queues only drop the head.
    nodes.forEach((node, index) => {
      if (container.children[index] !== node) container.insertBefore(node, container.children[index] || null);
    });
    for (const node of nodes) {
      const previous = old.get(node.dataset.key);
      if (!previous || node.classList.contains('sa-enter') || reduced() || typeof node.animate !== 'function') continue;
      const dy = previous.top - node.offsetTop;
      if (dy) node.animate([{ translate: '0 ' + dy + 'px' }, { translate: '0 0' }],
        { duration: 300, easing: 'cubic-bezier(.2,.8,.2,1)' });
    }
  }
  window.StreamAssist = { replay, show, progress, list, on(name, fn) {
    if (!['state', 'nowPlaying', 'queue', 'progress', 'hidden'].includes(name)) return;
    if (!listeners.has(name)) listeners.set(name, []);
    listeners.get(name).push(fn);
  }};
  function emit(name, value) { for (const fn of listeners.get(name) || []) fn(value); }
  let role = part !== 'queue' && typeof window.obsstudio !== 'undefined' ? 'player' : 'view';
  let socket, player, itemId, started = false, pending = [], backend = 'yt', media, scFrame, scWidget, scApi;
  function report(event, extra = {}) {
    if (itemId != null && socket?.readyState === WebSocket.OPEN)
      socket.send(JSON.stringify({ type: 'yt', item_id: itemId, event, ...extra }));
  }
  function stopMedia() {
    if (!media) return;
    media.pause();
    media.removeAttribute('src');
    media.load();
  }
  function stopSc() {
    if (scWidget) { try { scWidget.pause(); } catch (e) {} }
  }
  function ensureMedia() {
    if (media) return media;
    media = document.createElement('video');
    media.muted = true;
    Object.assign(media.style, { position: 'fixed', left: '-300px', width: '200px', height: '200px' });
    media.addEventListener('playing', () => {
      if (backend !== 'media' || started) return;
      started = true;
      report('started', { duration_ms: Math.round((media.duration || 0) * 1000) });
    });
    media.addEventListener('ended', () => { if (backend === 'media') report('ended'); });
    media.addEventListener('error', () => { if (backend === 'media') report('error', { code: 0 }); });
    document.body.append(media);
    return media;
  }
  function soundCloudApi() {
    if (window.SC) return Promise.resolve();
    if (!scApi) scApi = new Promise(resolve => {
      const script = document.createElement('script');
      script.src = 'https://w.soundcloud.com/player/api.js';
      script.onload = () => resolve();
      document.head.append(script);
    });
    return scApi;
  }
  function playSoundCloud(url) {
    soundCloudApi().then(() => {
      if (backend !== 'sc' || !window.SC) return;
      if (!scFrame) {
        scFrame = document.createElement('iframe');
        scFrame.allow = 'autoplay';
        Object.assign(scFrame.style, { position: 'fixed', left: '-300px', top: '0', width: '200px', height: '200px' });
        document.body.append(scFrame);
      }
      scFrame.src = 'https://w.soundcloud.com/player/?url=' + encodeURIComponent(url) + '&auto_play=true&hide_related=true&show_artwork=false';
      scWidget = SC.Widget(scFrame);
      scWidget.bind(SC.Widget.Events.PLAY, () => {
        if (backend !== 'sc' || started) return;
        scWidget.getDuration(ms => {
          if (backend !== 'sc' || started) return;
          started = true;
          report('started', { duration_ms: ms || 0 });
        });
      });
      scWidget.bind(SC.Widget.Events.FINISH, () => { if (backend === 'sc') report('ended'); });
      scWidget.bind(SC.Widget.Events.ERROR, () => { if (backend === 'sc') report('error', { code: 0 }); });
    });
  }
  function command(name, data) {
    if (name === 'YtPlay') {
      backend = 'yt'; stopMedia(); stopSc();
      itemId = data.item_id; started = false;
      if (!player) { pending.push([name, data]); return; }
      player.mute();
      player.loadVideoById({ videoId: data.video_id, startSeconds: data.start_ms / 1000 });
    } else if (name === 'MediaPlay') {
      backend = 'media'; stopSc();
      if (player) { try { player.stopVideo(); } catch (e) {} }
      itemId = data.item_id; started = false;
      const node = ensureMedia();
      node.muted = true;
      node.src = '/media/' + data.item_id;
      node.play().catch(() => report('error', { code: 0 }));
    } else if (name === 'ScPlay') {
      backend = 'sc'; stopMedia();
      if (player) { try { player.stopVideo(); } catch (e) {} }
      itemId = data.item_id; started = false;
      playSoundCloud(data.url);
    } else if (name === 'YtUnmute') {
      if (backend === 'yt' && player) player.unMute();
      else if (backend === 'media' && media) media.muted = false;
      else if (backend === 'sc' && scWidget) scWidget.setVolume(100);
    } else if (name === 'YtStop') {
      if (player) player.stopVideo();
      stopMedia(); stopSc();
      itemId = null;
    } else if (name === 'YtPause') {
      if (backend === 'yt' && player) player.pauseVideo();
      else if (backend === 'media' && media) media.pause();
      else if (backend === 'sc' && scWidget) scWidget.pause();
    } else if (name === 'YtResume') {
      if (backend === 'yt' && player) player.playVideo();
      else if (backend === 'media' && media) media.play();
      else if (backend === 'sc' && scWidget) scWidget.play();
    }
  }
  if (role === 'player') {
    let container = document.getElementById('sa-youtube');
    if (!container) {
      container = document.createElement('div'); container.id = 'sa-youtube';
      Object.assign(container.style, { position: 'fixed', left: '-300px', top: '0', width: '200px', height: '200px' });
      document.body.append(container);
    }
    window.onYouTubeIframeAPIReady = () => {
      const instance = new YT.Player('sa-youtube', { width: 200, height: 200,
        playerVars: { autoplay: 1, playsinline: 1 }, events: {
          onReady() { player = instance; for (const [name, data] of pending) command(name, data); pending = []; },
          onStateChange(e) {
            if (e.data === YT.PlayerState.PLAYING && !started) {
              started = true; report('started', { duration_ms: Math.round(instance.getDuration() * 1000) });
            } else if (e.data === YT.PlayerState.ENDED) report('ended');
          },
          onError(e) { report('error', { code: e && e.data }); }
        }
      });
    };
    const script = document.createElement('script'); script.src = 'https://www.youtube.com/iframe_api'; document.head.append(script);
  }
  function connect() {
    socket = new WebSocket(`ws://${location.host}/ws?role=${role}`);
    socket.onmessage = ({ data }) => {
      const message = JSON.parse(data);
      if (message === 'Reload') { location.reload(); return; }
      if (message.State) {
        const state = message.State;
        document.documentElement.dataset.mode = String(state.mode);
        emit('state', state); emit('nowPlaying', state.now); emit('queue', state.queue);
        emit('progress', state.progress_ms); emit('hidden', !state.visible);
      } else if (role === 'player') {
        const name = typeof message === 'string' ? message : Object.keys(message)[0];
        const value = typeof message === 'string' ? undefined : message[name];
        if (name === 'MediaPlay' || name === 'ScPlay' || player) command(name, value);
        else pending.push([name, value]);
      }
    };
    socket.onclose = (event) => {
      if (event.code === 4001) {
        role = 'view'; pending = []; itemId = null;
        if (player) { player.mute(); player.stopVideo(); }
      }
      setTimeout(connect, 2000);
    };
  }
  connect();
})();
