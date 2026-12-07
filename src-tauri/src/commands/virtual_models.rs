use serde::{Deserialize, Serialize};
use tauri::State;
use uuid::Uuid;

use crate::error::{AppError, AppResult};
use crate::state::AppState;
use crate::virtual_model::model::{RoutingMode, VirtualModelName};
use crate::virtual_model::store;

#[derive(Debug, Serialize)]
pub struct VirtualModelDto {
    pub name: String,
    pub mode: RoutingMode,
    pub subscription_ids: Vec<String>,
}

#[derive(Debug, Deserialize)]
pub struct UpdateVirtualModelInput {
    pub mode: RoutingMode,
    pub subscription_ids: Vec<String>,
}

#[tauri::command]
pub async fn list_virtual_models(state: State<'_, AppState>) -> AppResult<Vec<VirtualModelDto>> {
    let guard = state.virtual_models.read().await;
    let mut out = Vec::with_capacity(VirtualModelName::all().len());
    for name in VirtualModelName::all() {
        if let Some(cfg) = guard.get(&name) {
            out.push(VirtualModelDto {
                name: cfg.name.as_str().to_string(),
                mode: cfg.mode,
                subscription_ids: cfg.subscription_ids.iter().map(|id| id.to_string()).collect(),
            });
        }
    }
    Ok(out)
}

#[tauri::command]
pub async fn update_virtual_model(
    state: State<'_, AppState>,
    name: String,
    input: UpdateVirtualModelInput,
) -> AppResult<()> {
    let vm_name = VirtualModelName::parse(&name)
        .ok_or_else(|| AppError::UnknownVirtualModel(name.clone()))?;

    let ids: Result<Vec<Uuid>, _> = input
        .subscription_ids
        .iter()
        .map(|s| Uuid::parse_str(s))
        .collect();
    let ids = ids.map_err(|e| AppError::BadRequest(format!("invalid uuid: {e}")))?;

    let _edit = state.route_edits.lock().await;

    // 校验: 所有 subscription 必须存在, 且端点协议与虚拟模型匹配 (model-jev ↔ systemone)。
    // 桌面 / 网页 / TUI 共用本命令, 前端过滤只是体验, 这里才是隔离边界。
    {
        let subs = state.subscriptions.read().await;
        for id in &ids {
            let rt = subs
                .get(id)
                .ok_or_else(|| AppError::SubscriptionNotFound(id.to_string()))?;
            let g = rt.read().await;
            if let Some(reason) = vm_name.binding_rejection(g.row.endpoint_protocol, &g.row.display_name) {
                return Err(AppError::BadRequest(reason));
            }
        }
    }

    // 去重保序
    let mut seen = std::collections::HashSet::new();
    let deduped: Vec<Uuid> = ids
        .into_iter()
        .filter(|id| seen.insert(*id))
        .collect();

    let mut tx = state.db.begin().await?;
    store::save_mode_on(&mut tx, &vm_name, input.mode).await?;
    store::save_bindings_on(&mut tx, &vm_name, &deduped).await?;
    tx.commit().await?;

    let mut guard = state.virtual_models.write().await;
    if let Some(cfg) = guard.get_mut(&vm_name) {
        cfg.mode = input.mode;
        cfg.subscription_ids = deduped;
        cfg.last_used_index = 0;
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CustomTarget {
    pub subscription_id: Uuid,
    pub upstream_model_id: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct CustomVirtualModelInput {
    pub mode: RoutingMode,
    pub targets: Vec<CustomTarget>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct CustomVirtualModelDto {
    pub name: String,
    #[serde(flatten)]
    pub input: CustomVirtualModelInput,
}

#[tauri::command]
pub async fn list_custom_virtual_models(state: State<'_, AppState>) -> AppResult<Vec<CustomVirtualModelDto>> {
    let models = state.virtual_models.read().await;
    let mut result: Vec<_> = models.values().filter(|model| model.name.is_custom()).map(|model| {
        CustomVirtualModelDto {
            name: model.name.as_str().to_owned(),
            input: CustomVirtualModelInput {
                mode: model.mode,
                targets: model.subscription_ids.iter().enumerate().filter_map(|(i, id)| {
                    model.upstream_at(i).map(|upstream| CustomTarget {
                        subscription_id: *id,
                        upstream_model_id: upstream.to_owned(),
                    })
                }).collect(),
            },
        }
    }).collect();
    result.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(result)
}

#[tauri::command]
pub async fn create_custom_virtual_model(
    state: State<'_, AppState>,
    model: CustomVirtualModelDto,
) -> AppResult<()> {
    save_custom_model(&state, &model.name, model.input, true).await
}

#[tauri::command]
pub async fn update_custom_virtual_model(
    state: State<'_, AppState>,
    name: String,
    input: CustomVirtualModelInput,
) -> AppResult<()> {
    save_custom_model(&state, &name, input, false).await
}

async fn save_custom_model(
    state: &AppState,
    name: &str,
    input: CustomVirtualModelInput,
    create: bool,
) -> AppResult<()> {
    use crate::virtual_model::model::VirtualModelConfig;

    let name = VirtualModelName::custom(name)
        .ok_or_else(|| AppError::BadRequest("Invalid or reserved custom model name".into()))?;
    if create && state.search().is_reserved(name.as_str()) {
        return Err(AppError::BadRequest(format!("{} 已被联网搜索插件占用", name.as_str())));
    }
    if input.targets.is_empty() {
        return Err(AppError::BadRequest("Add at least one target".into()));
    }
    let _edit = state.route_edits.lock().await;
    let subscriptions = state.subscriptions.read().await;
    let mut ids = Vec::with_capacity(input.targets.len());
    let mut upstream_models = Vec::with_capacity(input.targets.len());
    // 同一订阅可以出现多次 (各配不同上游模型, issue #80), 但同一个 (订阅, 模型) 只能一次。
    let mut seen = std::collections::HashSet::new();
    for target in input.targets {
        let id = target.subscription_id;
        let sub = subscriptions.get(&id)
            .ok_or_else(|| AppError::SubscriptionNotFound(id.to_string()))?;
        let sub = sub.read().await;
        if let Some(reason) = name.binding_rejection(sub.row.endpoint_protocol, &sub.row.display_name) {
            return Err(AppError::BadRequest(reason));
        }
        let upstream = target.upstream_model_id.trim();
        if upstream.is_empty() || upstream.chars().count() > 160 {
            return Err(AppError::BadRequest("Enter an upstream model ID of 1–160 characters".into()));
        }
        if !seen.insert((id, upstream.to_owned())) {
            return Err(AppError::BadRequest(
                "The same subscription and upstream model may appear only once per route".into(),
            ));
        }
        ids.push(id);
        upstream_models.push(Some(upstream.to_owned()));
    }
    drop(subscriptions);

    let mut models = state.virtual_models.write().await;
    if models.contains_key(&name) == create {
        return Err(if create {
            AppError::BadRequest("Custom model name is already in use".into())
        } else {
            AppError::UnknownVirtualModel(name.as_str().to_owned())
        });
    }
    let mut tx = state.db.begin().await?;
    store::save_mode_on(&mut tx, &name, input.mode).await?;
    store::save_targets_on(&mut tx, &name, &ids, &upstream_models).await?;
    tx.commit().await?;
    models.insert(name.clone(), VirtualModelConfig {
        name,
        mode: input.mode,
        subscription_ids: ids,
        upstream_models,
        last_used_index: 0,
    });
    Ok(())
}

#[tauri::command]
pub async fn delete_custom_virtual_model(state: State<'_, AppState>, name: String) -> AppResult<()> {
    let vm = VirtualModelName::custom(&name).ok_or_else(|| AppError::UnknownVirtualModel(name))?;
    let _edit = state.route_edits.lock().await;
    let mut models = state.virtual_models.write().await;
    if !models.contains_key(&vm) {
        return Err(AppError::UnknownVirtualModel(vm.as_str().to_owned()));
    }
    let mut tx = state.db.begin().await?;
    store::save_bindings_on(&mut tx, &vm, &[]).await?;
    sqlx::query("DELETE FROM virtual_model_config WHERE virtual_model_name = ?")
        .bind(vm.as_str()).execute(&mut *tx).await?;
    tx.commit().await?;
    models.remove(&vm);
    state.session_affinity.lock().unwrap_or_else(|e| e.into_inner()).clear_model(&vm);
    Ok(())
}

// ============== 能力池总览 / 全局订阅顺序 ==============

/// 一次返回全部订阅的能力分类池条目 (按订阅 + 能力 + 优先级排序).
/// 池总览矩阵页需要: 逐个订阅 invoke `load_model_pool` 是 N 次往返。
#[tauri::command]
pub async fn list_model_pools(
    state: State<'_, AppState>,
) -> AppResult<Vec<crate::subscription::store::ModelPoolEntry>> {
    crate::subscription::store::load_all_model_pools(&state.db).await
}

/// 池订阅的全局展示顺序 (供池页「订阅顺序」UI)。
///
/// 全局顺序没有单独的存储 —— 它是「各能力模型 `subscription_ids` 的合并顺序」。
/// 读取时按 [`POOL_ORDER_READ_ORDER`] 依次取各能力模型的绑定顺序, 首次出现即入列。
#[tauri::command]
pub async fn list_pool_subscription_order(state: State<'_, AppState>) -> AppResult<Vec<String>> {
    let guard = state.virtual_models.read().await;
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for name in POOL_ORDER_READ_ORDER {
        if let Some(cfg) = guard.get(&name) {
            for id in &cfg.subscription_ids {
                if seen.insert(*id) {
                    out.push(id.to_string());
                }
            }
        }
    }
    Ok(out)
}

/// 读全局顺序时优先参考的能力模型: 主对话最常用, 放第一位最贴近直觉。
const POOL_ORDER_READ_ORDER: [VirtualModelName; 7] = [
    VirtualModelName::Llm,
    VirtualModelName::Chat,
    VirtualModelName::Vision,
    VirtualModelName::Multimodal,
    VirtualModelName::Speech,
    VirtualModelName::Embedding,
    VirtualModelName::Image,
];

/// 按给定的全局顺序重排所有能力池模型的订阅绑定 (只改顺序, 不改成员集)。
#[tauri::command]
pub async fn reorder_pool_subscriptions(
    state: State<'_, AppState>,
    order: Vec<String>,
) -> AppResult<()> {
    use crate::virtual_model::model::RoutingParadigm;

    let ids: Result<Vec<Uuid>, _> = order.iter().map(|s| Uuid::parse_str(s)).collect();
    let ids = ids.map_err(|e| AppError::BadRequest(format!("invalid uuid: {e}")))?;
    let rank: std::collections::HashMap<Uuid, usize> =
        ids.iter().enumerate().map(|(i, id)| (*id, i)).collect();

    // 1. 读快照, 算出每个能力模型「重排后的顺序」; 仅重排已绑定成员, 不增不删。
    let changes: Vec<(VirtualModelName, Vec<Uuid>)> = {
        let guard = state.virtual_models.read().await;
        let mut out = Vec::new();
        for name in VirtualModelName::all() {
            if name.paradigm() != RoutingParadigm::Pool {
                continue;
            }
            let Some(cfg) = guard.get(&name) else { continue };
            if cfg.subscription_ids.is_empty() {
                continue;
            }
            let before = cfg.subscription_ids.clone();
            let after = reorder_by_rank(&before, &rank);
            if after != before {
                out.push((name, after));
            }
        }
        out
    };

    if changes.is_empty() {
        return Ok(());
    }

    // 2. 落库 (不持锁, 与 update_virtual_model / sync_capability_bindings_from_pool 同序)
    for (name, new_ids) in &changes {
        store::save_bindings(&state.db, name, new_ids).await?;
    }

    // 3. 更新内存表
    let mut guard = state.virtual_models.write().await;
    for (name, new_ids) in changes {
        if let Some(cfg) = guard.get_mut(&name) {
            cfg.subscription_ids = new_ids;
            cfg.last_used_index = 0;
        }
    }
    Ok(())
}

/// 只按 rank 稳定重排: rank 里有的按序号升序, 没有的保持原相对顺序落到末尾。
/// 不改成员集 (只重排 `before` 里已有的元素)。
fn reorder_by_rank(
    before: &[Uuid],
    rank: &std::collections::HashMap<Uuid, usize>,
) -> Vec<Uuid> {
    let mut after = before.to_vec();
    after.sort_by_key(|id| rank.get(id).copied().unwrap_or(usize::MAX));
    after
}

#[cfg(test)]
mod pool_order_tests {
    use super::reorder_by_rank;
    use std::collections::HashMap;
    use uuid::Uuid;

    fn rank(ids: &[Uuid]) -> HashMap<Uuid, usize> {
        ids.iter().enumerate().map(|(i, id)| (*id, i)).collect()
    }

    #[test]
    fn reorders_members_by_global_rank() {
        let (a, b, c) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
        let out = reorder_by_rank(&[a, b, c], &rank(&[c, a, b]));
        assert_eq!(out, vec![c, a, b]);
    }

    #[test]
    fn keeps_membership_and_sinks_unknown_ids() {
        let (a, b, c, x) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
        let out = reorder_by_rank(&[a, b, c], &rank(&[c, a, x]));
        assert_eq!(out, vec![c, a, b]);
        assert!(!out.contains(&x), "不得改变成员集");
    }

    #[test]
    fn no_change_when_already_in_order() {
        let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
        let before = vec![a, b];
        assert_eq!(reorder_by_rank(&before, &rank(&[a, b])), before);
    }
}
