const repo = "chezhou9413/StonehearthRustRe";
const categories = {
  bug: "游戏错误", crash: "闪退", performance: "性能",
  multiplayer: "联机", mod: "模组", suggestion: "建议",
};
const utf8 = new TextEncoder();

//只向 GitHub 固定接口发请求，不转发玩家提供的地址、凭据或重定向。
async function github(path, auth, payload) {
  const response = await fetch("https://api.github.com" + path, {
    method: payload ? "POST" : "GET",
    //当前兼容日期支持手动处理跳转，下面的状态检查会拒绝所有 3xx 响应。
    redirect: "manual",
    headers: {
      "User-Agent": "StonehearthRustRe-Feedback",
      "Authorization": "Bearer " + auth,
      "Content-Type": "application/json",
      "Accept": "application/vnd.github+json",
    },
    body: JSON.stringify(payload),
  });
  if (!response.ok) throw new Error("GitHub HTTP " + response.status);
  return response.json();
}

//按 GitHub App 协议生成短期签名，只申请本仓库的 Issues 权限。
async function installationToken(secret) {
  const { clientId, pkcs8 } = JSON.parse(secret);
  const now = Math.floor(Date.now() / 1000);
  const encode = value => btoa(value).replaceAll("+", "-").replaceAll("/", "_").replace(/=+$/, "");
  const header = encode(JSON.stringify({ alg: "RS256", typ: "JWT" }));
  const claims = encode(JSON.stringify({ iat: now - 60, exp: now + 300, iss: clientId }));
  const message = header + "." + claims;
  const key = await crypto.subtle.importKey("pkcs8", Uint8Array.from(atob(pkcs8), c => c.charCodeAt(0)),
    { name: "RSASSA-PKCS1-v1_5", hash: "SHA-256" }, false, ["sign"]);
  const signature = await crypto.subtle.sign("RSASSA-PKCS1-v1_5", key, utf8.encode(message));
  const jwt = message + "." + encode(String.fromCharCode(...new Uint8Array(signature)));
  const installation = await github("/repos/" + repo + "/installation", jwt);
  const result = await github("/app/installations/" + installation.id + "/access_tokens", jwt, {
    repositories: ["StonehearthRustRe"], permissions: { issues: "write" },
  });
  return result.token;
}

//不接受客户端指定仓库、标签、附件地址或任意 Issue 字段。
function valid(data) {
  return data && typeof data.kind === "string" && Object.hasOwn(categories, data.kind)
    && typeof data.version === "string" && /^\d{1,6}\.\d{1,6}\.\d{1,6}$/.test(data.version)
    && typeof data.environment === "string" && data.environment.length <= 12000
    && typeof data.previous === "boolean" && data.previous === (data.kind === "crash")
    && typeof data.log === "string" && utf8.encode(data.log).length <= 128 * 1024
    && typeof data.description === "string" && data.description.length <= 3000
    && (data.description.trim().length > 0 || (data.previous && data.log.trim().length > 0));
}

//用户文本放进缩进代码块，不解析外部图片、提及和任务指令。
function issue(data, logId) {
  const text = value => value.replaceAll("@", "＠").replace(/[\u0000-\u0009\u000b-\u001f\u202a-\u202e\u2066-\u2069]/g, "");
  const block = value => text(value).split("\n").map(line => "    " + line).join("\n");
  const description = data.description.trim() || "上次运行异常退出";
  const heading = Array.from(text(description).split("\n")[0]).slice(0, 72).join("");
  const title = "[" + categories[data.kind] + "] " + heading;
  const parts = ["游戏内反馈 · v" + data.version, "### 玩家描述", block(description)];
  if (data.environment) parts.push("### 当前运行环境", block(data.environment));
  if (logId) parts.push((data.previous ? "上次" : "本次") + "日志仅开发者可见，保留 30 天。编号 " + logId);
  return { title, body: parts.join("\n\n") };
}

//重复提交返回原编号。日志只有 KV 读取权限持有者能查看，接收端不提供下载路由。
async function submit(data, env) {
  const digest = await crypto.subtle.digest("SHA-256", utf8.encode(JSON.stringify([
    data.kind, data.version, data.description, data.environment, data.log,
  ])));
  const key = "receipt:" + Array.from(new Uint8Array(digest), b => b.toString(16).padStart(2, "0")).join("");
  const previous = await env.REPORTS.get(key);
  if (previous) return Number(previous);
  const token = await installationToken(env.GITHUB_APP);
  const logId = data.log ? crypto.randomUUID() : null;
  if (logId) await env.REPORTS.put("log:" + logId, data.log, { expirationTtl: 30 * 86400 });
  let created;
  try {
    created = await github("/repos/" + repo + "/issues", token, issue(data, logId));
  } catch (error) {
    if (logId) await env.REPORTS.delete("log:" + logId);
    throw error;
  }
  //GitHub 已接受时，即使回执缓存写入失败也把真实编号返回给玩家。
  try {
    await env.REPORTS.put(key, String(created.number), { expirationTtl: 600 });
  } catch {
    console.error("无法写入反馈回执", created.number);
  }
  return created.number;
}

export default {
  //仅处理限定大小的客户端 JSON 请求，不记录正文和来源地址。
  async fetch(request, env) {
    if (new URL(request.url).pathname !== "/feedback") return new Response(null, { status: 404 });
    if (request.method !== "POST") return new Response(null, { status: 405 });
    if (!env.GITHUB_APP) return new Response(null, { status: 503 });
    if (request.headers.get("Content-Type") !== "application/json" || request.headers.has("Content-Encoding")) {
      return new Response(null, { status: 415 });
    }
    const bytes = Number(request.headers.get("Content-Length"));
    if (!bytes || bytes > 512 * 1024) return new Response(null, { status: 413 });
    const ip = request.headers.get("CF-Connecting-IP");
    if (!ip || !(await env.PER_SOURCE.limit({ key: ip })).success) return new Response(null, { status: 429 });
    let data;
    try {
      data = await request.json();
    } catch {
      return new Response(null, { status: 400 });
    }
    if (!valid(data)) return new Response(null, { status: 400 });
    if (!(await env.PER_SITE.limit({ key: "feedback" })).success) return new Response(null, { status: 429 });
    try {
      const number = await submit(data, env);
      return Response.json({ number }, { status: 201 });
    } catch (error) {
      console.error("提交反馈失败", error.message);
      return new Response(null, { status: 502 });
    }
  },
};
