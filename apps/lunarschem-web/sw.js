// SPDX-License-Identifier: GPL-3.0-or-later
// LunarSchem Web IDE Service Worker — precaches app shell & WASM bundle for
// offline reload while bypassing cross-origin / non-GET BYOA assistant calls.

const CACHE_PREFIX = "lunarschem-web-";
const CACHE_VERSION = "__LUNARSCHEM_CACHE_VERSION__";
const CACHE_NAME = `${CACHE_PREFIX}${CACHE_VERSION}`;

const PRECACHE_URLS = [
  "./",
  "./index.html",
  "./manifest.webmanifest",
  "./icons/icon.svg",
  "./favicon.ico",
  "./icons/favicon.svg",
  "./icons/favicon-32.png",
  "./icons/icon-192.png",
  "./icons/icon-512.png",
  "./icons/icon-maskable-512.png",
  "./icons/apple-touch-icon-180.png",
  "./pkg/lunarschem_web.js",
  "./sim/ngspice_worker.js",
  "./sim/ngspice.js",
];

// Large assets are NOT fetched at install. Precaching them there doubled a ~20 MB
// download that raced the page's own request, and a dropped transfer on mobile
// surfaced as "FetchEvent.respondWith received an error".
//
// `sim/ngspice.wasm` and `sim/codemodels/*` are cached when they are first used.
// The app's own files (`pkg/`, listed by `cargo xtask web`) are loaded before this
// worker controls the page on a first visit, and belong to the version before after an
// update. So the page asks for them with `keep-app-files` once it has started.
const APP_FILES = ["__LUNARSCHEM_APP_FILES__"];

const FETCH_ATTEMPTS = 3;

async function fetchWithRetry(request) {
  let lastError;
  for (let attempt = 0; attempt < FETCH_ATTEMPTS; attempt += 1) {
    try {
      return await fetch(request);
    } catch (err) {
      lastError = err;
      await new Promise((resolve) => setTimeout(resolve, 500 * (attempt + 1)));
    }
  }
  throw lastError;
}

self.addEventListener("install", (event) => {
  event.waitUntil(
    (async () => {
      const cache = await caches.open(CACHE_NAME);
      await Promise.all(
        PRECACHE_URLS.map(async (url) => {
          try {
            const response = await fetch(new Request(url, { cache: "reload" }));
            if (response && response.ok) {
              await cache.put(url, response);
            }
          } catch (_err) {
            // Allow install to proceed if an individual optional asset fails transiently.
          }
        })
      );
      await self.skipWaiting();
    })()
  );
});

self.addEventListener("activate", (event) => {
  event.waitUntil(
    (async () => {
      const keys = await caches.keys();
      await Promise.all(
        keys
          .filter((key) => key.startsWith(CACHE_PREFIX) && key !== CACHE_NAME)
          .map((key) => caches.delete(key))
      );
      await self.clients.claim();
    })()
  );
});

let keeping = null;

self.addEventListener("message", (event) => {
  if (event.data === "keep-app-files") {
    keeping ??= keepAppFiles().finally(() => {
      keeping = null;
    });
    event.waitUntil(keeping);
  }
});

async function keepAppFiles() {
  const cache = await caches.open(CACHE_NAME);
  for (const url of APP_FILES) {
    if (await cache.match(url)) {
      continue;
    }
    try {
      // `no-cache` asks the server whether the copy the browser has is still right, so a file
      // that was just loaded is not sent again, and one of an older version is not kept.
      const response = await fetch(new Request(url, { cache: "no-cache" }));
      if (response && response.ok) {
        await cache.put(url, response);
      }
    } catch (_err) {
      // Offline again already: the next start asks once more.
    }
  }
}

self.addEventListener("fetch", (event) => {
  if (event.request.method !== "GET") {
    return;
  }

  let url;
  try {
    url = new URL(event.request.url);
  } catch (_err) {
    return;
  }

  if (
    (url.protocol !== "http:" && url.protocol !== "https:") ||
    url.origin !== self.location.origin
  ) {
    return;
  }

  const isNavigation =
    event.request.mode === "navigate" ||
    url.pathname.endsWith("/") ||
    url.pathname.endsWith("/index.html");

  if (isNavigation) {
    event.respondWith(networkFirstNavigation(event.request));
    return;
  }

  event.respondWith(cacheFirstAsset(event.request));
});

async function networkFirstNavigation(request) {
  const cache = await caches.open(CACHE_NAME);
  try {
    const response = await fetch(request);
    if (response && response.ok) {
      await cache.put(request, response.clone());
    }
    return response;
  } catch (_err) {
    const cached =
      (await cache.match(request)) ||
      (await cache.match("./index.html")) ||
      (await cache.match("./"));
    if (cached) {
      return cached;
    }
    return new Response("LunarSchem offline cache unavailable", {
      status: 503,
      statusText: "Service Unavailable",
    });
  }
}

async function cacheFirstAsset(request) {
  const cache = await caches.open(CACHE_NAME);
  const cached = await cache.match(request);
  if (cached) {
    return cached;
  }

  const response = await fetchWithRetry(request);
  if (response && response.ok && response.type === "basic") {
    // Cache best-effort; never fail the page's request because of a cache write.
    cache.put(request, response.clone()).catch(() => {});
  }
  return response;
}
