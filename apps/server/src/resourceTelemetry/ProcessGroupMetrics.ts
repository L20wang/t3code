import type { ResourceTelemetryProcess } from "@t3tools/contracts";
import * as Cause from "effect/Cause";
import * as Effect from "effect/Effect";
import * as Layer from "effect/Layer";
import * as Metric from "effect/Metric";
import * as Ref from "effect/Ref";

import * as ServerConfig from "../config.ts";
import { metricAttributes } from "../observability/Metrics.ts";
import { providerProcessGroup } from "./Model.ts";
import * as ResourceTelemetry from "./ResourceTelemetry.ts";

const SAMPLE_INTERVAL = "1 minute";

const residentBytes = Metric.gauge("t3_process_group_resident_bytes", {
  description: "Resident memory of the server's processes, summed by group.",
  attributes: { unit: "By" },
});
const cpuPercent = Metric.gauge("t3_process_group_cpu_percent", {
  description: "CPU use of the server's processes, summed by group; 100 is one full core.",
  attributes: { unit: "%" },
});
const processCount = Metric.gauge("t3_process_group_count", {
  description: "Processes in each group.",
  attributes: { unit: "{process}" },
});
const layerMemory = Metric.gauge("t3_process_layer_resident_bytes", {
  description: "Resident bytes by process role, independent of the provider subtree totals.",
  attributes: { unit: "By" },
});
const layerCpu = Metric.gauge("t3_process_layer_cpu_percent", {
  description: "CPU by process role; 100 is one full core.",
  attributes: { unit: "%" },
});
const layerCount = Metric.gauge("t3_process_layer_count", {
  description: "Processes by role.",
  attributes: { unit: "{process}" },
});

const OTHER_GROUPS: ReadonlyArray<readonly [RegExp, string]> = [
  [/chrom/, "browser"],
  [/^(?:ba|z|fi|da|c)?sh(?:\.exe)?$|^pwsh|^powershell|^cmd\.exe$/, "terminal"],
];
const childGroup = (name: string, command: string) =>
  providerProcessGroup(name, command) ??
  OTHER_GROUPS.find(([pattern]) => pattern.test(name.toLowerCase()))?.[1] ??
  "other";

export interface ProcessGroupTotals {
  readonly residentBytes: number;
  readonly cpuPercent: number;
  readonly count: number;
}

function groupProcesses(
  processes: ReadonlyArray<ResourceTelemetryProcess>,
  roles: Map<string, ProcessGroupTotals>,
): ReadonlyMap<string, ProcessGroupTotals> {
  const byPid = new Map(processes.map((process) => [process.identity.pid, process]));
  const serverPid = processes.find((process) => process.category === "server")?.identity.pid;
  // Each direct child of the server names the group of its whole subtree.
  const groupOf = (process: ResourceTelemetryProcess): [string, string] => {
    if (process.category === "server") return ["server", "server"];
    if (process.category === "resource-monitor") return ["resource-monitor", "resource-monitor"];
    if (process.category.startsWith("electron-")) return ["electron", process.category];
    let current = process;
    let mcp = false;
    // Bounded by the table size, in case a reused PID makes the parent chain loop.
    for (let step = 0; step < processes.length; step++) {
      if (/(?:^|[-_.])mcp(?:[-_.]|$)/i.test(current.name)) mcp = true;
      if (current.ppid === serverPid) {
        const group = childGroup(current.name, current.command);
        if (mcp) return [group, "mcp"];
        if (providerProcessGroup(current.name, current.command)) {
          return [group, current === process ? "provider" : "provider-child"];
        }
        return [group, group];
      }
      const parent = byPid.get(current.ppid);
      if (parent === undefined || parent.identity.startTimeMs > current.identity.startTimeMs) break;
      current = parent;
    }
    return ["other", "other"];
  };
  const totals = new Map<string, ProcessGroupTotals>();
  const add = (
    target: Map<string, ProcessGroupTotals>,
    group: string,
    process: ResourceTelemetryProcess,
  ) => {
    const total = target.get(group) ?? { residentBytes: 0, cpuPercent: 0, count: 0 };
    target.set(group, {
      residentBytes: total.residentBytes + process.residentBytes,
      cpuPercent: total.cpuPercent + process.cpuPercent,
      count: total.count + 1,
    });
  };
  for (const process of processes) {
    const [group, role] = groupOf(process);
    add(totals, group, process);
    add(roles, role, process);
  }
  return totals;
}

/**
 * Exports process totals by group while OTLP metrics export is on. Sampling walks the process
 * table, which an idle server otherwise never does, so only a server exporting metrics pays for
 * it, once a minute.
 */
export const layer = Layer.effectDiscard(
  Effect.gen(function* () {
    const config = yield* ServerConfig.ServerConfig;
    if (config.otlpMetricsUrl === undefined) return;
    const telemetry = yield* ResourceTelemetry.ResourceTelemetry;
    // A group that empties reads zero rather than holding its last value.
    const seen = new Set<string>();
    const seenRoles = new Set<string>();
    const sample = Effect.fn("ProcessGroupMetrics.sample")(function* () {
      const roles = new Map<string, ProcessGroupTotals>();
      const totals = groupProcesses((yield* telemetry.refresh).processes, roles);
      for (const role of roles.keys()) seenRoles.add(role);
      for (const role of seenRoles) {
        const total = roles.get(role);
        const attributes = metricAttributes({ role });
        yield* Metric.update(
          Metric.withAttributes(layerMemory, attributes),
          total?.residentBytes ?? 0,
        );
        yield* Metric.update(Metric.withAttributes(layerCpu, attributes), total?.cpuPercent ?? 0);
        yield* Metric.update(Metric.withAttributes(layerCount, attributes), total?.count ?? 0);
      }
      for (const group of totals.keys()) seen.add(group);
      for (const group of seen) {
        const total = totals.get(group) ?? { residentBytes: 0, cpuPercent: 0, count: 0 };
        const attributes = metricAttributes({ group });
        yield* Metric.update(Metric.withAttributes(residentBytes, attributes), total.residentBytes);
        yield* Metric.update(Metric.withAttributes(cpuPercent, attributes), total.cpuPercent);
        yield* Metric.update(Metric.withAttributes(processCount, attributes), total.count);
      }
    });
    // A failing collector would otherwise leave these series silently absent, so the first
    // failure and the recovery are logged; the repeats stay at debug.
    const failing = yield* Ref.make(false);
    const recordSuccess = Ref.getAndSet(failing, false).pipe(
      Effect.flatMap((wasFailing) =>
        wasFailing ? Effect.logInfo("process group metrics sample recovered") : Effect.void,
      ),
    );
    const recordFailure = (error: ResourceTelemetry.ResourceTelemetryRefreshFailed) => {
      const cause = Cause.fail(error);
      return Ref.getAndSet(failing, true).pipe(
        Effect.flatMap((wasFailing) =>
          wasFailing
            ? Effect.logDebug("process group metrics sample failed", cause)
            : Effect.logWarning("process group metrics are not exported: sample failed", cause),
        ),
        Effect.annotateLogs({ operation: error.operation }),
      );
    };
    // The first sample waits one interval: the resource monitor sidecar starts with the server
    // and cannot answer until its handshake completes.
    yield* Effect.sleep(SAMPLE_INTERVAL).pipe(
      Effect.andThen(sample()),
      Effect.andThen(recordSuccess),
      Effect.catch(recordFailure),
      Effect.forever,
      Effect.forkScoped,
    );
  }),
);
