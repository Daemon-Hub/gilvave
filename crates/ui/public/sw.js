/**
 * Gilvave Service Worker
 * Caches emoji CDN assets into CacheStorage ('gilvave-emojis-v1') and
 * origin-scoped media files into 'gilvave-files-v1' with RFC 9110 Range support.
 */

const CACHE_NAME = 'gilvave-emojis-v1';
const FILES_CACHE_NAME = 'gilvave-files-v1';

const allowedApiOrigins = new Set([self.location.origin]);
if (self.location.hostname === '127.0.0.1' || self.location.hostname === 'localhost') {
  allowedApiOrigins.add('https://127.0.0.1:3131');
  allowedApiOrigins.add('http://127.0.0.1:3131');
  allowedApiOrigins.add('https://localhost:3131');
  allowedApiOrigins.add('http://localhost:3131');
}

function parseByteRange(rangeHeader, total) {
  if (!rangeHeader || total <= 0) {
    return null;
  }
  const match = /^bytes=(\d*)-(\d*)$/i.exec(rangeHeader.trim());
  if (!match) {
    return { invalid: true };
  }
  const startRaw = match[1];
  const endRaw = match[2];
  if (startRaw === '' && endRaw === '') {
    return { invalid: true };
  }

  let start;
  let end;
  if (startRaw === '') {
    const suffixLen = Number.parseInt(endRaw, 10);
    if (!Number.isFinite(suffixLen) || suffixLen <= 0) {
      return { invalid: true };
    }
    start = Math.max(total - suffixLen, 0);
    end = total - 1;
  } else {
    start = Number.parseInt(startRaw, 10);
    end = endRaw === '' ? total - 1 : Number.parseInt(endRaw, 10);
    if (!Number.isFinite(start) || !Number.isFinite(end)) {
      return { invalid: true };
    }
    end = Math.min(end, total - 1);
  }

  if (start < 0 || start >= total || start > end) {
    return { invalid: true };
  }

  return { invalid: false, start, end };
}

self.addEventListener('install', () => {
  self.skipWaiting();
});

self.addEventListener('activate', (event) => {
  event.waitUntil(
    (async () => {
      const keys = await caches.keys();
      await Promise.all(
        keys
          .filter(
            (k) =>
              (k.startsWith('gilvave-emojis-') && k !== CACHE_NAME) ||
              (k.startsWith('gilvave-files-') && k !== FILES_CACHE_NAME)
          )
          .map((k) => caches.delete(k))
      );
      await self.clients.claim();
    })()
  );
});

self.addEventListener('message', (event) => {
  const data = event.data;
  if (!data || typeof data !== 'object') {
    return;
  }
  if (data.type === 'SET_API_ORIGIN' && typeof data.origin === 'string') {
    try {
      const parsed = new URL(data.origin);
      if (parsed.protocol === 'http:' || parsed.protocol === 'https:') {
        allowedApiOrigins.add(parsed.origin);
      }
    } catch (_err) {
      // Ignore malformed origins
    }
  } else if (data.type === 'CLEAR_USER_CACHE') {
    event.waitUntil(caches.delete(FILES_CACHE_NAME));
  }
});

self.addEventListener('fetch', (event) => {
  const request = event.request;
  if (request.method !== 'GET') {
    return;
  }

  const url = new URL(request.url);

  // 1. Origin-scoped file caching (/files/*) with RFC-compliant Range support
  if (url.pathname.startsWith('/files/') && allowedApiOrigins.has(url.origin)) {
    event.respondWith(
      caches.open(FILES_CACHE_NAME).then(async (cache) => {
        const rangeHeader = request.headers.get('range');
        const cached = await cache.match(request, { ignoreSearch: true });

        if (cached && rangeHeader) {
          const blob = await cached.blob();
          const total = blob.size;
          const parsed = parseByteRange(rangeHeader, total);
          if (!parsed || parsed.invalid) {
            return new Response(null, {
              status: 416,
              statusText: 'Range Not Satisfiable',
              headers: {
                'Content-Range': `bytes */${total}`,
              },
            });
          }
          const { start, end } = parsed;
          const chunk = blob.slice(start, end + 1);
          return new Response(chunk, {
            status: 206,
            statusText: 'Partial Content',
            headers: {
              'Content-Range': `bytes ${start}-${end}/${total}`,
              'Accept-Ranges': 'bytes',
              'Content-Length': String(chunk.size),
              'Content-Type': cached.headers.get('Content-Type') || 'application/octet-stream',
            },
          });
        }

        if (cached) {
          return cached;
        }

        try {
          const response = await fetch(request);
          if (response && response.ok && !rangeHeader) {
            cache.put(request, response.clone());
          }
          return response;
        } catch (_err) {
          return new Response('Offline: file not found in cache', { status: 404 });
        }
      })
    );
    return;
  }

  // 2. Emoji CDN assets caching
  const isEmojiAsset =
    (url.hostname === 'cdn.jsdelivr.net' &&
      (url.pathname.includes('/@lobehub/fluent-emoji') ||
        url.pathname.includes('/emoji-datasource') ||
        url.pathname.includes('/twemoji/'))) ||
    (url.hostname === 'fonts.gstatic.com' && url.pathname.includes('/notoemoji/'));

  if (!isEmojiAsset) {
    return;
  }

  event.respondWith(
    caches.open(CACHE_NAME).then(async (cache) => {
      const cached = await cache.match(request);
      if (cached) {
        return cached;
      }
      try {
        const response = await fetch(request);
        if (response && (response.ok || response.type === 'opaque')) {
          cache.put(request, response.clone());
        }
        return response;
      } catch (err) {
        throw err;
      }
    })
  );
});
