import { useMemo } from "react";
import { useQuery } from "@tanstack/react-query";
import { Toggle } from "@/components/Toggle";
import {
  Select,
  SelectContent,
  SelectGroup,
  SelectItem,
  SelectLabel,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { useT } from "@/i18n";
import { useSubscriptions } from "@/hooks/useSubscriptions";
import { useVirtualModels } from "@/hooks/useVirtualModels";
import { api } from "@/api/tauri";
import { vmNameToSlot } from "@/lib/virtualModels";
import type { CapabilityCategory, TaskRoutingSettings, VirtualModelDto } from "@/types";
import type { SettingsForm } from "./useSettingsForm";

/** 6 类任务, 顺序与后端 classify 的输出一致 (展示也按这个顺序)。 */
const TASK_IDS = ["coding", "docs", "image_gen", "vision", "chat", "translate"] as const;
type TaskId = (typeof TASK_IDS)[number];

/** capability ↔ 池 VM 名。order 即 POOL_VM_ORDER。 */
const POOL_CAP_BY_VM: Record<string, CapabilityCategory> = {
  "model-vision": "vision",
  "model-llm": "llm",
  "model-multimodal": "multimodal",
  "model-speech": "speech",
  "model-embedding": "embedding",
  "model-chat": "chat",
  "model-image": "image",
};

/** 与 Rust 侧 TaskRoutingSettings::default 一致; 老 settings.json 没有该字段时按这份展示。 */
const DEFAULT_TASK_ROUTING: TaskRoutingSettings = {
  enabled: false,
  fallback_model: "model-fable",
  rules: [
    { task: "coding", target: "model-opus" },
    { task: "docs", target: "model-haiku" },
    { task: "image_gen", target: "model-image" },
    { task: "vision", target: "model-vision" },
    { task: "chat", target: "model-sonnet" },
    { task: "translate", target: "model-llm" },
  ],
};

/** 下拉项 */
interface VmOption {
  value: string;
  /** 分组名 (optgroup label); "整体" 里是 "虚拟模型整体", "model-haiku" 里是真实模型名 */
  group: "整体" | string;
  /** 显示文本; 分组内缩进 */
  label: string;
}

/** 为一个虚拟模型构建所有可选 target:
 *  - 值=模型名 本身  → 走整体调度
 *  - 值=模型名:真实模型 → 锁定到池链/四槽里某个具体真实模型
 * 真实模型来源:
 *  - 池 VM: api.listModelPools() 里同 capability 的 enabled 条目
 *  - 经典 VM: 订阅 model_slots 对应槽位非空值 (去重)
 */
function buildVmOptions(
  vm: VirtualModelDto,
  subs: ReturnType<typeof useSubscriptions>,
  pools: { subscription_id: string; capability: CapabilityCategory; model_name: string; enabled: boolean }[],
): VmOption[] {
  const out: VmOption[] = [{ value: vm.name, group: "整体", label: vm.name }];

  // 池 VM: 从 subscription_model_pool 里拿 capability 匹配的真实模型
  const poolCap = POOL_CAP_BY_VM[vm.name];
  if (poolCap) {
    const seen = new Set<string>();
    for (const e of pools) {
      if (!e.enabled || e.capability !== poolCap) continue;
      if (seen.has(e.model_name)) continue;
      seen.add(e.model_name);
      out.push({
        value: `${vm.name}:${e.model_name}`,
        group: "整体",
        label: `  └ ${e.model_name}`,
      });
    }
    return out;
  }

  // 经典 VM: 四槽 / fallback / jev —— 从绑定的订阅里把对应槽位非空值收集出来
  const slot = vmNameToSlot(vm.name);
  const subsMap = new Map((subs.data ?? []).map((s) => [s.id, s]));
  const seen = new Set<string>();
  if (slot) {
    for (const subId of vm.subscription_ids) {
      const sub = subsMap.get(subId);
      const model = sub?.model_slots?.[slot]?.trim();
      if (model && !seen.has(model)) {
        seen.add(model);
        out.push({
          value: `${vm.name}:${model}`,
          group: "整体",
          label: `  └ ${model}`,
        });
      }
    }
  } else if (vm.name === "model-fallback") {
    // fallback 用 fallback 槽
    for (const subId of vm.subscription_ids) {
      const sub = subsMap.get(subId);
      const model = sub?.model_slots?.fallback?.trim();
      if (model && !seen.has(model)) {
        seen.add(model);
        out.push({
          value: `${vm.name}:${model}`,
          group: "整体",
          label: `  └ ${model}`,
        });
      }
    }
  } else if (vm.name === "model-jev") {
    for (const subId of vm.subscription_ids) {
      const sub = subsMap.get(subId);
      const model = sub?.model_slots?.jev?.trim();
      if (model && !seen.has(model)) {
        seen.add(model);
        out.push({
          value: `${vm.name}:${model}`,
          group: "整体",
          label: `  └ ${model}`,
        });
      }
    }
  }

  return out;
}

/**
 * 任务路由 (model-auto): 客户端模型名写 model-auto 即按请求内容自动识别任务类型并路由。
 * 下拉层次: 虚拟模型整体 + 它挂的真实模型 (选具体真实模型则锁定那一个)。
 */
export function TaskRoutingSection({ form }: { form: SettingsForm }) {
  const { t } = useT();
  const vms = useVirtualModels();
  const subs = useSubscriptions();
  const pools = useQuery({
    queryKey: ["model-pools"],
    queryFn: () => api.listModelPools(),
  });
  const tr = form.settings.data?.task_routing ?? DEFAULT_TASK_ROUTING;

  // 构造所有下拉项: 按虚拟模型分组, 每组第一条是整体项, 后面缩进列出真实模型
  const allOptions = useMemo<VmOption[]>(() => {
    const arr: VmOption[] = [];
    for (const vm of vms.data ?? []) {
      const groupName = vm.name;
      arr.push({ value: `__group__:${groupName}`, group: groupName, label: "" });
      for (const opt of buildVmOptions(vm, subs, pools.data ?? [])) {
        arr.push({ ...opt, group: groupName });
      }
    }
    return arr;
  }, [vms.data, subs.data, pools.data]);

  // 下拉去重分组头: 过滤掉 __group__ 虚拟行, 用 SelectGroup 渲染
  const grouped = useMemo(() => {
    const m = new Map<string, VmOption[]>();
    for (const opt of allOptions) {
      if (opt.value.startsWith("__group__:")) continue;
      const arr = m.get(opt.group) ?? [];
      arr.push(opt);
      m.set(opt.group, arr);
    }
    return m;
  }, [allOptions]);

  function save(next: TaskRoutingSettings) {
    void form.changeTaskRouting(next);
  }

  function setRule(task: TaskId, target: string) {
    const rules = TASK_IDS.map((id) =>
      id === task
        ? { task: id, target }
        : (tr.rules.find((r) => r.task === id) ?? { task: id, target: tr.fallback_model }),
    );
    const extras = tr.rules.filter((r) => !TASK_IDS.includes(r.task as TaskId));
    save({ ...tr, rules: [...rules, ...extras] });
  }

  function ruleTarget(task: TaskId): string {
    return tr.rules.find((r) => r.task === task)?.target ?? tr.fallback_model;
  }

  /** 显示选中 target 的标签: 把 "model-haiku:xxx" 显示成 "model-haiku / xxx" */
  function displayLabel(target: string): string {
    const [vm, real] = target.split(":");
    if (real) return `${vm} / ${real}`;
    return target;
  }

  return (
    <div className="card section">
      <div className="card-head">
        <div className="card-title">{t("settings.taskRouting.title")}</div>
      </div>
      <div className="card-body">
        <div className="setting-row">
          <div className="label-col">
            {t("settings.taskRouting.enabled.label")}
            <div className="desc">{t("settings.taskRouting.desc")}</div>
          </div>
          <Toggle
            checked={tr.enabled}
            onChange={(v) => save({ ...tr, enabled: v })}
            aria-label={t("settings.taskRouting.enabled.label")}
          />
        </div>
        {tr.enabled && (
          <>
            <div className="setting-row">
              <div className="label-col">
                {t("settings.taskRouting.fallback.label")}
                <div className="desc">{t("settings.taskRouting.fallback.desc")}</div>
              </div>
              <Select
                value={tr.fallback_model}
                onValueChange={(v) => save({ ...tr, fallback_model: v.startsWith("__group__:") ? tr.fallback_model : v })}
              >
                <SelectTrigger style={{ maxWidth: 280 }}>
                  <SelectValue placeholder={tr.fallback_model}>
                    <span style={{ fontFamily: "monospace" }}>{displayLabel(tr.fallback_model)}</span>
                  </SelectValue>
                </SelectTrigger>
                <SelectContent style={{ maxHeight: 360 }}>
                  {[...grouped.entries()].map(([group, opts]) => (
                    <SelectGroup key={group}>
                      <SelectLabel>{group}</SelectLabel>
                      {opts.map((opt) => (
                        <SelectItem key={opt.value} value={opt.value}>
                          {opt.label}
                        </SelectItem>
                      ))}
                    </SelectGroup>
                  ))}
                </SelectContent>
              </Select>
            </div>
            {TASK_IDS.map((task) => (
              <div className="setting-row" key={task}>
                <div className="label-col">{t(`settings.taskRouting.task.${task}`)}</div>
                <Select value={ruleTarget(task)} onValueChange={(v) => setRule(task, v)}>
                  <SelectTrigger style={{ maxWidth: 280 }}>
                    <SelectValue placeholder={ruleTarget(task)}>
                      <span style={{ fontFamily: "monospace" }}>{displayLabel(ruleTarget(task))}</span>
                    </SelectValue>
                  </SelectTrigger>
                  <SelectContent style={{ maxHeight: 360 }}>
                    {[...grouped.entries()].map(([group, opts]) => (
                      <SelectGroup key={group}>
                        <SelectLabel>{group}</SelectLabel>
                        {opts.map((opt) => (
                          <SelectItem key={opt.value} value={opt.value}>
                            {opt.label}
                          </SelectItem>
                        ))}
                      </SelectGroup>
                    ))}
                  </SelectContent>
                </Select>
              </div>
            ))}
            <div className="field-hint">{t("settings.taskRouting.autoSaveHint")}</div>
          </>
        )}
      </div>
    </div>
  );
}
