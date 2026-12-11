import dgram from "node:dgram";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";

interface LinkConfig {
  desktop_udp: string;
  device_udp: string;
  direct_fallback: boolean;
}

function loadConfig(): LinkConfig {
  const defaults: LinkConfig = {
    desktop_udp: "127.0.0.1:47890",
    device_udp: "192.168.6.173:4210",
    direct_fallback: true,
  };
  try {
    const p = path.join(os.homedir(), ".config", "vfd-link", "config.json");
    const parsed = JSON.parse(fs.readFileSync(p, "utf8"));
    return { ...defaults, ...parsed };
  } catch {
    return defaults;
  }
}

function splitHostPort(addr: string): [string, number] {
  const idx = addr.lastIndexOf(":");
  return [addr.slice(0, idx), Number(addr.slice(idx + 1))];
}

function mapToolDetail(toolName: string): string {
  const t = toolName.toLowerCase();
  if (/command|shell|bash|exec|terminal/.test(t)) return "SH";
  if (/edit|write|patch|replace|apply/.test(t)) return "ED";
  if (/read|view|grep|find|list|glob/.test(t)) return "RD";
  if (/web|browser|fetch|search|http/.test(t)) return "WB";
  if (/agent|swarm|task|workflow/.test(t)) return "AG";
  return "TL";
}

function emitVfdEvent(ev: {
  sid: string;
  st: "START" | "THINK" | "TOOL" | "WAIT" | "ERR" | "DONE" | "IDLE";
  dt?: string;
  ttl?: number;
  tool_name?: string;
  summary?: string;
}) {
  const cfg = loadConfig();
  const [deskHost, deskPort] = splitHostPort(cfg.desktop_udp);
  const [devHost, devPort] = splitHostPort(cfg.device_udp);

  const hubPayload = Buffer.from(
    JSON.stringify({
      src: "DSH",
      sid: ev.sid || "dsh",
      st: ev.st,
      dt: ev.dt ?? "",
      ttl: ev.ttl ?? 0,
      tool_name: ev.tool_name ?? "",
      workspace: path.basename(process.cwd()),
      summary: ev.summary ?? "",
    }),
  );

  const sock = dgram.createSocket("udp4");
  let acked = false;

  const timer = setTimeout(() => {
    if (!acked && cfg.direct_fallback) {
      const fwPayload = Buffer.from(
        JSON.stringify({
          cmd: "agent",
          src: "DSH",
          sid: (ev.sid || "dsh").slice(0, 16),
          st: ev.st,
          dt: (ev.dt ?? "").slice(0, 2),
          ttl: ev.ttl ?? 0,
        }),
      );
      sock.send(fwPayload, devPort, devHost, () => sock.close());
    } else {
      sock.close();
    }
  }, 25);

  sock.once("message", () => {
    acked = true;
    clearTimeout(timer);
    sock.close();
  });

  sock.send(hubPayload, deskPort, deskHost);
}

/**
 * Cordis / DSH 插件入口
 */
export const name = "vfd-status";

export function apply(ctx: any) {
  ctx.on?.("session/start", (e: any) =>
    emitVfdEvent({ sid: e?.sessionId ?? "dsh", st: "START", dt: "HI", ttl: 10, summary: "DSH started" }),
  );
  ctx.on?.("turn/start", (e: any) =>
    emitVfdEvent({ sid: e?.sessionId ?? "dsh", st: "THINK", dt: "RN", ttl: 60, summary: "DSH thinking" }),
  );
  ctx.on?.("tool/before", (e: any) => {
    const tool = e?.toolName ?? e?.name ?? "tool";
    emitVfdEvent({
      sid: e?.sessionId ?? "dsh",
      st: "TOOL",
      dt: mapToolDetail(tool),
      ttl: 60,
      tool_name: tool,
      summary: `Running ${tool}`,
    });
  });
  ctx.on?.("permission/request", (e: any) =>
    emitVfdEvent({ sid: e?.sessionId ?? "dsh", st: "WAIT", dt: "WT", ttl: 120, summary: "Waiting for approval" }),
  );
  ctx.on?.("turn/error", (e: any) =>
    emitVfdEvent({ sid: e?.sessionId ?? "dsh", st: "ERR", dt: "ER", ttl: 10, summary: String(e?.message ?? "Error") }),
  );
  ctx.on?.("turn/end", (e: any) =>
    emitVfdEvent({ sid: e?.sessionId ?? "dsh", st: "DONE", dt: "OK", ttl: 5, summary: "DSH completed" }),
  );
}
