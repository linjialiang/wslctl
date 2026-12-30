import { execFileSync } from "node:child_process";
import { repository } from "../package/files.mjs";

function commitSha(value) {
  const sha = typeof value === "string" ? value : value?.sha;
  if (!/^[a-f0-9]{40}$/.test(sha)) throw new Error("Invalid remote commit");
  return sha;
}

function github(repo, { GH_TOKEN, GITHUB_SERVER_URL }) {
  if (!GH_TOKEN || GITHUB_SERVER_URL !== "https://github.com") {
    throw new Error("Expected GitHub.com Actions and release token");
  }
  const call = api(`https://api.github.com/repos/${repo}`, `Bearer ${GH_TOKEN}`);
  function gh(...args) {
    return execFileSync("gh", args, { maxBuffer: 128 << 20, stdio: "pipe", timeout: 180000,
      env: { PATH: process.env.PATH, HOME: process.env.HOME, GH_TOKEN, GH_REPO: repo } });
  }
  return {
    releasesUrl: `https://github.com/${repo}/releases`,
    async mainCommit() {
      return commitSha((await call("branches/main")).commit);
    },
    async tagCommit(tag) {
      // /commits/<name> can also resolve branches. Require the exact tag ref.
      const ref = await call(`git/ref/tags/${tag}`, { allowMissing: true });
      if (ref === undefined) return undefined;
      if (ref.ref !== `refs/tags/${tag}`) throw new Error("Unexpected GitHub ref");
      let target = ref.object;
      for (let depth = 0; target.type === "tag" && depth < 5; depth++) {
        target = (await call(`git/tags/${commitSha(target)}`)).object;
      }
      if (target.type !== "commit") throw new Error("Expected a commit tag");
      return commitSha(target);
    },
    createTag(tag, commit) {
      return call("git/refs", { method: "POST", body: { ref: `refs/tags/${tag}`, sha: commit } });
    },
    async find(tag) {
      // Draft releases are visible to the author using the list API.
      const data = gh("api", "--paginate", "--slurp", `repos/${repo}/releases?per_page=100`);
      return JSON.parse(data).flat().find((entry) => entry.tag_name === tag);
    },
    create(fields) {
      gh("release", "create", fields.tag_name, "--verify-tag", "--draft",
        "--title", fields.name, "--notes", fields.body, ...(fields.prerelease ? ["--prerelease"] : []));
    },
    upload(release, name) {
      gh("release", "upload", release.tag_name, `dist/${name}`);
    },
    download(release, asset) {
      return gh("release", "download", release.tag_name, "--pattern", asset.name, "--output", "-");
    },
    finish(release) {
      if (release.draft) gh("release", "edit", release.tag_name, "--draft=false");
    },
  };
}

async function request(url, options, { allowMissing, download } = {}) {
  const response = await fetch(url, { ...options, redirect: "manual", signal: AbortSignal.timeout(180000) });
  if (response.ok || (allowMissing && response.status === 404)) return response;
  if (download && [301, 302, 303, 307, 308].includes(response.status) && response.headers.has("location")) {
    return response;
  }
  const { status } = response;
  const retryAfter = response.headers.get("retry-after");
  throw Object.assign(new Error(`Release API returned HTTP ${status}`), { status, retryAfter });
}

function https(url) {
  const parsed = new URL(url);
  if (parsed.protocol !== "https:" || parsed.username || parsed.password) {
    throw new Error("Expected HTTPS URL");
  }
  return parsed;
}

function api(base, authorization, accept) {
  return async (path, { method = "GET", body, download = false, allowMissing = false, discard = false } = {}) => {
    const url = https(new URL(path, base + "/"));
    if (!url.href.startsWith(base + "/")) throw new Error("Release API path outside repository");
    const headers = { Authorization: authorization };
    if (accept) headers.Accept = accept;
    if (body && !(body instanceof FormData)) {
      headers["Content-Type"] = "application/json";
      body = JSON.stringify(body);
    }
    // Download redirects can point at signed object storage. Never forward credentials there.
    if (download) {
      let current = url;
      for (let redirects = 0; redirects < 6; redirects++) {
        const result = await request(current, { method, headers: redirects ? {} : headers }, { download });
        if (result.ok) return Buffer.from(await result.arrayBuffer());
        current = https(new URL(result.headers.get("location"), current));
      }
      throw new Error("Too many download redirects");
    }
    const response = await request(url, { method, headers, body }, { allowMissing });
    if (response.status === 404) return undefined;
    const text = await response.text();
    if (method === "GET" && !text) throw new Error("Empty release API response");
    return !discard && text ? JSON.parse(text) : undefined;
  };
}

function gitee(repo, { WSLCTL_GITEE_TOKEN }) {
  if (!WSLCTL_GITEE_TOKEN) throw new Error("Missing Gitee Go private variable");
  const call = api(`https://gitee.com/api/v5/repos/${repo}`, `Bearer ${WSLCTL_GITEE_TOKEN}`);
  // Never mistake a malformed or partial list for proof that a tag or file is absent.
  async function* pages(path, filters = {}) {
    const seen = new Set();
    for (let page = 1; ; page++) {
      const query = new URLSearchParams({ ...filters, per_page: 100, page });
      const items = await call(`${path}?${query}`);
      if (!Array.isArray(items) || items.length > 100
          || items.some((item) => typeof item?.name !== "string" || !item.name)) {
        throw new Error("Invalid Gitee listing");
      }
      if (!items.length) return;
      const first = items[0].id ?? items[0].name;
      if (seen.has(first)) throw new Error("Repeated Gitee listing page");
      seen.add(first);
      yield items;
      if (items.length < 100) return;
    }
  }
  return {
    releasesUrl: `https://gitee.com/${repo}/releases`,
    // The paginated tag listing can lag a successful create.
    tagReadbackAttempts: 3,
    async mainCommit() {
      return commitSha((await call("branches/main")).commit);
    },
    async tagCommit(tag) {
      for await (const tags of pages("tags", { sort: "updated", direction: "desc" })) {
        const match = tags.find((item) => item.name === tag);
        if (match) return commitSha(match.commit);
      }
    },
    createTag(tag, commit) {
      return call("tags", { method: "POST", body: { tag_name: tag, refs: commit }, discard: true });
    },
    async find(tag) {
      const entry = await call(`releases/tags/${tag}`, { allowMissing: true });
      // For a missing release Gitee can return either HTTP 200 with JSON null or 404.
      if (entry == null) return undefined;
      if (entry.tag_name !== tag || !Number.isSafeInteger(entry.id) || entry.id <= 0) {
        throw new Error("Invalid Gitee release");
      }
      const assets = [];
      for await (const items of pages(`releases/${entry.id}/attach_files`)) {
        if (items.some((a) => !Number.isSafeInteger(a.id) || a.id <= 0)) {
          throw new Error("Invalid Gitee attachment ID");
        }
        assets.push(...items);
      }
      return { ...entry, assets };
    },
    create(fields) {
      return call("releases", { method: "POST", body: fields, discard: true });
    },
    upload(release, name, bytes) {
      const body = new FormData();
      body.append("file", new Blob([bytes]), name);
      return call(`releases/${release.id}/attach_files`, { method: "POST", body, discard: true });
    },
    download(release, asset) {
      return call(`releases/${release.id}/attach_files/${asset.id}/download`, { download: true });
    },
  };
}

function cnb(repo, { CNB_TOKEN }) {
  if (!CNB_TOKEN) throw new Error("Missing CNB job token");
  const call = api(`https://api.cnb.cool/${repo}/-`, `Bearer ${CNB_TOKEN}`, "application/vnd.cnb.api+json");
  return {
    releasesUrl: `https://cnb.cool/${repo}/-/releases`,
    async mainCommit() {
      return commitSha((await call("git/branches/main")).commit);
    },
    async tagCommit(tag) {
      const ref = await call(`git/tags/${tag}`, { allowMissing: true });
      if (ref === undefined) return undefined;
      if (ref.name !== tag) throw new Error("Unexpected CNB tag");
      return commitSha(ref.target_type === "commit" ? ref.target : ref.commit);
    },
    createTag(tag, commit) {
      return call("git/tags", { method: "POST", body: { name: tag, target: commit } });
    },
    find(tag) {
      return call(`releases/tags/${tag}`, { allowMissing: true });
    },
    create(fields) {
      return call("releases", { method: "POST", body: fields, discard: true });
    },
    async upload(release, name, bytes) {
      const upload = await call(`releases/${release.id}/asset-upload-url`, { method: "POST",
        body: { asset_name: name, size: bytes.length, overwrite: false, ttl: 0 } });
      await request(https(upload.upload_url), { method: "PUT", body: bytes });
      // Confirmation is status-only. Its response may be empty or plain text.
      await call(upload.verify_url, { method: "POST", discard: true });
    },
    download(release, asset) {
      return call(`releases/download/${release.tag_name}/${encodeURIComponent(asset.name)}`, { download: true });
    },
  };
}

export function client(platform, env = process.env) {
  const repo = repository(platform, env);
  switch (platform) {
    case "github": return github(repo, env);
    case "gitee": return gitee(repo, env);
    case "cnb": return cnb(repo, env);
    default: throw new Error("Unknown release platform");
  }
}
