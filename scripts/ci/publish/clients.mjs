import { execFileSync } from "node:child_process";

function repoPath(name) {
  if (!name || !/^[\w.-]+(?:\/[\w.-]+)+$/.test(name)
      || name.split("/").some((part) => part === "." || part === "..")) {
    throw new Error("Invalid repository path");
  }
  return name;
}

function github({ GITHUB_REPOSITORY, GH_TOKEN, GITHUB_SERVER_URL }) {
  if (!GH_TOKEN || GITHUB_SERVER_URL !== "https://github.com") {
    throw new Error("Expected GitHub.com Actions and release token");
  }
  const repo = repoPath(GITHUB_REPOSITORY);
  function gh(...args) {
    return execFileSync("gh", args, { maxBuffer: 128 << 20,
      env: { PATH: process.env.PATH, HOME: process.env.HOME, GH_TOKEN, GH_REPO: repo } });
  }
  return {
    verifyTag(tag, commit) {
      return gh("api", `repos/${repo}/commits/${tag}`, "--jq", ".sha").toString().trim() === commit;
    },
    async find(tag) {
      // Draft releases are visible to the author using the list API.
      const data = gh("api", "--paginate", "--slurp", `repos/${repo}/releases?per_page=100`);
      return JSON.parse(data).flat().find((entry) => entry.tag_name === tag);
    },
    create(fields) {
      gh("release", "create", fields.tag_name, "--verify-tag", "--draft",
        "--title", fields.name, "--notes", fields.body, ...(fields.prerelease ? ["--prerelease"] : []));
      return this.find(fields.tag_name);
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

async function request(url, options = {}, allowMissing = false) {
  const response = await fetch(url, { ...options, redirect: "manual", signal: AbortSignal.timeout(180000) });
  if (response.ok || (allowMissing && response.status === 404)) return response;
  throw new Error(`Release API returned HTTP ${response.status}`);
}

function https(url) {
  const parsed = new URL(url);
  if (parsed.protocol !== "https:" || parsed.username || parsed.password) {
    throw new Error("Expected HTTPS URL");
  }
  return parsed;
}

function api(base, authorization) {
  return async (path, { method = "GET", body, download = false, allowMissing = false } = {}) => {
    const url = https(new URL(path, base + "/"));
    if (!url.href.startsWith(base + "/")) throw new Error("Release API path outside repository");
    const headers = { Authorization: authorization };
    if (body && !(body instanceof FormData) && !(body instanceof URLSearchParams)) {
      headers["Content-Type"] = "application/json";
      body = JSON.stringify(body);
    }
    // Download redirects can point at signed object storage. Never forward credentials there.
    if (download) {
      let current = url;
      for (let redirects = 0; redirects < 6; redirects++) {
        const result = await fetch(current, { headers: redirects ? {} : headers, redirect: "manual",
          signal: AbortSignal.timeout(180000) });
        if (result.ok) return Buffer.from(await result.arrayBuffer());
        if (![301, 302, 303, 307, 308].includes(result.status) || !result.headers.has("location")) {
          throw new Error(`Release download returned HTTP ${result.status}`);
        }
        current = https(new URL(result.headers.get("location"), current));
      }
      throw new Error("Too many download redirects");
    }
    const response = await request(url, { method, headers, body }, allowMissing);
    if (response.status === 404) return undefined;
    const text = await response.text();
    return text ? JSON.parse(text) : undefined;
  };
}

function gitee({ WSLCTL_GITEE_REPO, WSLCTL_GITEE_TOKEN }) {
  if (!WSLCTL_GITEE_TOKEN) throw new Error("Missing Gitee Go private variable");
  const call = api(`https://gitee.com/api/v5/repos/${repoPath(WSLCTL_GITEE_REPO)}`,
    `Bearer ${WSLCTL_GITEE_TOKEN}`);
  return {
    async verifyTag(tag, commit) {
      for (let page = 1; ; page++) {
        const tags = await call(`tags?sort=updated&direction=desc&per_page=100&page=${page}`);
        const match = tags.find((item) => item.name === tag);
        if (match) return match.commit.sha === commit;
        if (tags.length < 100) return false;
      }
    },
    async find(tag) {
      const entry = await call(`releases/tags/${tag}`, { allowMissing: true });
      if (entry) entry.assets = await call(`releases/${entry.id}/attach_files?per_page=100`);
      return entry;
    },
    async create(fields) {
      await call("releases", { method: "POST", body: new URLSearchParams(fields) });
      return this.find(fields.tag_name);
    },
    upload(release, name, bytes) {
      const body = new FormData();
      body.append("file", new Blob([bytes]), name);
      return call(`releases/${release.id}/attach_files`, { method: "POST", body });
    },
    download(release, asset) {
      return call(`releases/${release.id}/attach_files/${asset.id}/download`, { download: true });
    },
  };
}

function cnb({ CNB_REPO_SLUG, CNB_TOKEN }) {
  if (!CNB_TOKEN) throw new Error("Missing CNB job token");
  const call = api(`https://api.cnb.cool/${repoPath(CNB_REPO_SLUG)}/-`, `Bearer ${CNB_TOKEN}`);
  return {
    async verifyTag(tag, commit) {
      const ref = await call(`git/tags/${tag}`);
      return ref.commit?.sha === commit || (ref.target_type === "commit" && ref.target === commit);
    },
    find(tag) {
      return call(`releases/tags/${tag}`, { allowMissing: true });
    },
    create(fields) {
      return call("releases", { method: "POST", body: fields });
    },
    async upload(release, name, bytes) {
      const upload = await call(`releases/${release.id}/asset-upload-url`, { method: "POST",
        body: { asset_name: name, size: bytes.length, overwrite: false, ttl: 0 } });
      await request(https(upload.upload_url), { method: "PUT", body: bytes });
      await call(upload.verify_url, { method: "POST" });
    },
    download(release, asset) {
      return call(`releases/download/${release.tag_name}/${encodeURIComponent(asset.name)}`, { download: true });
    },
  };
}

export function client(platform, env = process.env) {
  switch (platform) {
    case "github": return github(env);
    case "gitee": return gitee(env);
    case "cnb": return cnb(env);
    default: throw new Error("Unknown release platform");
  }
}
