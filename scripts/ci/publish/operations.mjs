// Only report known operations and status codes. Raw provider errors can contain credentials or signed URLs.
export class ReleaseError extends Error {}

// Only emit fixed hints. Provider response bodies can contain tokens or signed URLs.
export function giteeHint(error) {
  if (!(error instanceof ReleaseError)) return "";
  switch (error.cause?.status) {
    case 401: return "Check the private WSLCTL_GITEE_TOKEN variable and token expiry.";
    case 403: return "Check projects scope, repository write access and protected tag rules.";
    case 404: return "Check WSLCTL_GITEE_REPO, repository access and attachment IDs.";
    case 409:
    case 422: return "Check tag SHA and release fields before retrying. Never move an existing tag.";
    case 413: return "Check Gitee file size and repository attachment quotas.";
    case 400:
    case 415: return "Check Gitee OpenAPI v5 fields and content type (JSON for tag/release, multipart for files).";
    default: return "";
  }
}

const networkCodes = new Set(["EAI_AGAIN", "ECONNRESET", "ETIMEDOUT", "EPIPE", "UND_ERR_SOCKET",
  "UND_ERR_CONNECT_TIMEOUT", "UND_ERR_HEADERS_TIMEOUT", "UND_ERR_BODY_TIMEOUT"]);

function failure(error) {
  // gh reports the HTTP status on stderr and the process exit code in status.
  const status = error.status >= 400 && error.status < 600 ? error.status
    : Number(/\bHTTP (\d{3})\b/.exec(error.stderr?.toString())?.[1]);
  if (status) return { detail: `HTTP ${status}`, transient: [408, 429, 500, 502, 503, 504].includes(status) };
  const code = error.cause?.code || error.code;
  if (error.name === "TimeoutError" || networkCodes.has(code)) {
    return { detail: error.name === "TimeoutError" ? "timeout" : code, transient: true };
  }
  if (Number.isInteger(error.status)) return { detail: `exit ${error.status}` };
  return { detail: "unexpected response or provider error" };
}

// Never replay a create call. For uploads, the caller must re-read and verify the release first.
export async function retryTransient(error, attempt, operation) {
  const { detail, transient } = failure(error);
  if (!transient || attempt >= 3) return false;
  let delay = 1000 * attempt;
  if (error.retryAfter) {
    const value = error.retryAfter;
    const wait = /^\d+$/.test(value) ? 1000 * Number(value) : Date.parse(value) - Date.now();
    if (wait > 30000) return false;
    if (Number.isFinite(wait)) delay = Math.max(delay, wait);
  }
  console.warn(`${operation} returned ${detail}. Retrying in ${delay} ms (${attempt + 1}/3).`);
  await new Promise((resolve) => setTimeout(resolve, delay));
  return true;
}

async function run(operation, action, readOnly = false) {
  for (let attempt = 1; ; attempt++) {
    try {
      return await action();
    } catch (error) {
      if (readOnly && await retryTransient(error, attempt, operation)) continue;
      throw new ReleaseError(`${operation} failed (${failure(error).detail})`, { cause: error });
    }
  }
}

export function operations(remote) {
  return {
    tagReadbackAttempts: remote.tagReadbackAttempts ?? 1,
    mainCommit: () => run("Read main", () => remote.mainCommit(), true),
    tagCommit: (tag) => run("Read tag", () => remote.tagCommit(tag), true),
    find: (tag) => run("Read release", () => remote.find(tag), true),
    createTag: (tag, commit) => run("Create tag", () => remote.createTag(tag, commit)),
    create: (fields) => run("Create release", () => remote.create(fields)),
    upload: (release, name, data) => run(`Upload ${name}`, () => remote.upload(release, name, data)),
    download: (release, asset) => run(`Download ${asset.name}`, () => remote.download(release, asset), true),
    finish: remote.finish && ((release) => run("Publish draft", () => remote.finish(release))),
  };
}
