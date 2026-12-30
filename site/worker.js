// Runs for the home page's clips and the promo video alone (`run_worker_first` in wrangler.jsonc). Safari plays a video
// only from a server that answers `Range` with 206, and Cloudflare's static assets always send the whole file.
export default {
  async fetch(request, env) {
    const whole = await env.ASSETS.fetch(request);
    const headers = new Headers(whole.headers);
    headers.set('Accept-Ranges', 'bytes');
    const asked = /^bytes=(\d*)-(\d*)$/.exec(request.headers.get('Range') ?? '');
    const stale = request.headers.has('If-Range') && request.headers.get('If-Range') !== headers.get('ETag');
    if (request.method !== 'GET' || whole.status !== 200 || !asked || !(asked[1] || asked[2]) || stale) {
      return new Response(whole.body, { status: whole.status, headers });
    }
    const file = await whole.arrayBuffer();
    const size = file.byteLength;
    // `bytes=-500` is the last 500 bytes.
    const start = asked[1] ? Number(asked[1]) : Math.max(0, size - Number(asked[2]));
    const end = asked[1] && asked[2] ? Math.min(Number(asked[2]), size - 1) : size - 1;
    if (start > end) return new Response(null, { status: 416, headers: { 'Content-Range': `bytes */${size}` } });
    headers.set('Content-Range', `bytes ${start}-${end}/${size}`);
    headers.set('Content-Length', String(end - start + 1));
    return new Response(file.slice(start, end + 1), { status: 206, headers });
  },
};
