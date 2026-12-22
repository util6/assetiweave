import { invoke } from "@tauri-apps/api/core";
import { fallbackAssets } from "../../mock/catalog";
import type {
  ApplyAssetGroupMountResult,
  ApplySkillGroupExclusiveMountResult,
  AssetGroup,
  AssetGroupDetail,
  AssetGroupInput,
  SkillGroupExclusiveMountInput,
  SkillGroupExclusiveMountPreview,
} from "../../types";
import { isTauriRuntime } from "../runtime";
import {
  fallbackMountStatus,
  getStoredFallbackMountStatuses,
  getStoredFallbackProfiles,
  getStoredFallbackSkillGroups,
  resolveFallbackGroupDetail,
  setStoredFallbackMountStatuses,
  setStoredFallbackSkillGroups,
} from "./shared";

export async function listSkillGroups(): Promise<AssetGroupDetail[]> {
  try {
    return await invoke<AssetGroupDetail[]>("list_skill_groups");
  } catch (error) {
    if (isTauriRuntime()) {
      throw error;
    }
    return getStoredFallbackSkillGroups();
  }
}

export async function createSkillGroup(
  input: AssetGroupInput,
): Promise<AssetGroupDetail> {
  const trimmedName = input.name.trim();
  if (trimmedName.length === 0) {
    throw new Error("Invalid skill group input");
  }
  const parsedInput: AssetGroupInput = {
    ...input,
    name: trimmedName,
  };

  try {
    return await invoke<AssetGroupDetail>("create_skill_group", {
      input: parsedInput,
    });
  } catch (error) {
    if (isTauriRuntime()) {
      throw error;
    }
    const now = new Date().toISOString();
    const detail: AssetGroupDetail = {
      group: {
        id: parsedInput.id ?? crypto.randomUUID(),
        name: parsedInput.name,
        description: parsedInput.description ?? null,
        color: parsedInput.color ?? "#10b981",
        asset_kind: "skill",
        display_icon: parsedInput.display_icon ?? null,
        icon_svg: parsedInput.icon_svg ?? null,
        enabled: parsedInput.enabled ?? true,
        sort_order:
          parsedInput.sort_order ?? getStoredFallbackSkillGroups().length * 10,
        rules: parsedInput.rules ?? {
          source_ids: [],
          relative_path_globs: [],
          name_contains: null,
        },
        created_at: now,
        updated_at: now,
      },
      members: [],
      manual_asset_ids: [],
    };
    const groups = [...getStoredFallbackSkillGroups(), detail];
    setStoredFallbackSkillGroups(groups);
    return detail;
  }
}

export async function updateSkillGroup(
  group: AssetGroup,
): Promise<AssetGroupDetail> {
  try {
    return await invoke<AssetGroupDetail>("update_skill_group", { group });
  } catch (error) {
    if (isTauriRuntime()) {
      throw error;
    }
    const groups = getStoredFallbackSkillGroups().map((detail) =>
      detail.group.id === group.id
        ? resolveFallbackGroupDetail({ ...detail, group })
        : detail,
    );
    setStoredFallbackSkillGroups(groups);
    return (
      groups.find((detail) => detail.group.id === group.id) ??
      resolveFallbackGroupDetail({ group, members: [], manual_asset_ids: [] })
    );
  }
}

export async function deleteSkillGroup(groupId: string): Promise<void> {
  try {
    await invoke<void>("delete_skill_group", { groupId });
  } catch (error) {
    if (isTauriRuntime()) {
      throw error;
    }
    setStoredFallbackSkillGroups(
      getStoredFallbackSkillGroups().filter(
        (detail) => detail.group.id !== groupId,
      ),
    );
  }
}

export async function setSkillGroupManualMembers(
  groupId: string,
  assetIds: string[],
): Promise<AssetGroupDetail> {
  try {
    return await invoke<AssetGroupDetail>("set_skill_group_manual_members", {
      groupId,
      assetIds,
    });
  } catch (error) {
    if (isTauriRuntime()) {
      throw error;
    }
    const existingGroups = getStoredFallbackSkillGroups();
    const beforeDetail = existingGroups.find(
      (detail) => detail.group.id === groupId,
    );
    const groups = existingGroups.map((detail) =>
      detail.group.id === groupId
        ? resolveFallbackGroupDetail({
            ...detail,
            manual_asset_ids: [...new Set(assetIds)],
          })
        : detail,
    );
    setStoredFallbackSkillGroups(groups);
    const afterDetail =
      groups.find((detail) => detail.group.id === groupId) ??
      getStoredFallbackSkillGroups()[0]!;
    syncFallbackAutoMountedMembers(beforeDetail, afterDetail);
    return afterDetail;
  }
}

function syncFallbackAutoMountedMembers(
  beforeDetail: AssetGroupDetail | undefined,
  afterDetail: AssetGroupDetail,
) {
  if (!beforeDetail?.group.enabled || !afterDetail.group.enabled) {
    return;
  }
  const beforeIds = new Set(beforeDetail.members.map((item) => item.asset_id));
  if (beforeIds.size === 0) {
    return;
  }
  const addedIds = [
    ...new Set(
      afterDetail.members
        .map((item) => item.asset_id)
        .filter((assetId) => !beforeIds.has(assetId)),
    ),
  ];
  if (addedIds.length === 0) {
    return;
  }
  const profiles = getStoredFallbackProfiles();
  const statuses = getStoredFallbackMountStatuses();
  const nextStatusByKey = new Map(
    statuses.map((status) => [
      `${status.asset_id}:${status.profile_id}`,
      status,
    ]),
  );
  let changed = false;
  for (const profile of profiles) {
    if (!profile.enabled || !profile.supported_kinds.includes("skill")) {
      continue;
    }
    const allBeforeMounted = [...beforeIds].every(
      (assetId) =>
        nextStatusByKey.get(`${assetId}:${profile.id}`)?.state === "mounted",
    );
    if (!allBeforeMounted) {
      continue;
    }
    for (const assetId of addedIds) {
      const key = `${assetId}:${profile.id}`;
      if (nextStatusByKey.get(key)?.state === "mounted") {
        continue;
      }
      nextStatusByKey.set(key, fallbackMountStatus(assetId, profile.id, true));
      changed = true;
    }
  }
  if (changed) {
    setStoredFallbackMountStatuses([...nextStatusByKey.values()]);
  }
}

export async function applySkillGroupMount(
  groupId: string,
  profileId: string,
  enabled: boolean,
): Promise<ApplyAssetGroupMountResult> {
  try {
    return await invoke<ApplyAssetGroupMountResult>("apply_skill_group_mount", {
      groupId,
      profileId,
      enabled,
    });
  } catch (error) {
    if (isTauriRuntime()) {
      throw error;
    }

    return {
      group_id: groupId,
      profile_id: profileId,
      enabled,
      requested_count: 0,
      updated_count: 0,
      error_count: 0,
      mounts: [],
      statuses: [],
      errors: [],
    };
  }
}

function normalizeExclusiveMountInput(
  input: SkillGroupExclusiveMountInput,
  dryRun: boolean,
): SkillGroupExclusiveMountInput {
  if (
    input.group_ids.length === 0 ||
    !input.group_ids.every((id) => id.trim().length > 0) ||
    input.profile_id.trim().length === 0 ||
    input.mount_selected !== true
  ) {
    throw new Error("Invalid exclusive skill group mount input");
  }
  return {
    ...input,
    group_ids: input.group_ids.map((id) => id.trim()),
    profile_id: input.profile_id.trim(),
    dry_run: dryRun,
  };
}

export async function previewSkillGroupExclusiveMount(
  input: SkillGroupExclusiveMountInput,
): Promise<SkillGroupExclusiveMountPreview> {
  const parsedInput = normalizeExclusiveMountInput(input, true);

  try {
    return await invoke<SkillGroupExclusiveMountPreview>(
      "preview_skill_group_exclusive_mount",
      { input: parsedInput },
    );
  } catch (error) {
    if (isTauriRuntime()) {
      throw error;
    }

    return buildFallbackExclusiveMountPreview(parsedInput);
  }
}

export async function applySkillGroupExclusiveMount(
  input: SkillGroupExclusiveMountInput,
): Promise<ApplySkillGroupExclusiveMountResult> {
  const parsedInput = normalizeExclusiveMountInput(input, false);

  try {
    return await invoke<ApplySkillGroupExclusiveMountResult>(
      "apply_skill_group_exclusive_mount",
      { input: parsedInput },
    );
  } catch (error) {
    if (isTauriRuntime()) {
      throw error;
    }

    return applyFallbackExclusiveMount(parsedInput);
  }
}

function buildFallbackExclusiveMountPreview(
  input: SkillGroupExclusiveMountInput,
): SkillGroupExclusiveMountPreview {
  const profile = getStoredFallbackProfiles().find(
    (candidate) => candidate.id === input.profile_id,
  );
  if (
    !profile ||
    !profile.enabled ||
    !profile.supported_kinds.includes("skill")
  ) {
    throw new Error(
      `profile does not support skill assets: ${input.profile_id}`,
    );
  }

  const skillAssetById = new Map(
    fallbackAssets
      .filter((asset) => asset.kind === "skill")
      .map((asset) => [asset.id, asset]),
  );
  const selectedSkillIds = new Set<string>();
  const groupIds: string[] = [];
  const seenGroupIds = new Set<string>();
  for (const groupId of input.group_ids) {
    if (seenGroupIds.has(groupId)) {
      continue;
    }
    seenGroupIds.add(groupId);
    const detail = getStoredFallbackSkillGroups().find(
      (group) => group.group.id === groupId,
    );
    if (!detail?.group.enabled) {
      continue;
    }

    groupIds.push(detail.group.id);
    for (const member of detail.members) {
      if (skillAssetById.has(member.asset_id)) {
        selectedSkillIds.add(member.asset_id);
      }
    }
  }

  const statuses = getStoredFallbackMountStatuses();
  const keep: SkillGroupExclusiveMountPreview["keep"] = [];
  const mount: SkillGroupExclusiveMountPreview["mount"] = [];
  const unmount: SkillGroupExclusiveMountPreview["unmount"] = [];

  for (const assetId of selectedSkillIds) {
    const asset = skillAssetById.get(assetId);
    if (!asset) {
      continue;
    }
    const status = statuses.find(
      (candidate) =>
        candidate.asset_id === assetId && candidate.profile_id === profile.id,
    );
    if (status?.state === "mounted") {
      keep.push({ asset_id: asset.id, name: asset.name });
    } else {
      mount.push({ asset_id: asset.id, name: asset.name });
    }
  }

  for (const asset of skillAssetById.values()) {
    if (selectedSkillIds.has(asset.id)) {
      continue;
    }
    const status = statuses.find(
      (candidate) =>
        candidate.asset_id === asset.id && candidate.profile_id === profile.id,
    );
    if (status?.state === "mounted") {
      unmount.push({ asset_id: asset.id, name: asset.name });
    }
  }

  const selected_skill_ids = [...selectedSkillIds].sort();
  keep.sort(compareExclusiveMountItems);
  mount.sort(compareExclusiveMountItems);
  unmount.sort(compareExclusiveMountItems);

  return {
    profile_id: profile.id,
    group_ids: groupIds,
    selected_skill_ids,
    keep,
    mount,
    unmount,
    skipped: [],
    keep_count: keep.length,
    mount_count: mount.length,
    unmount_count: unmount.length,
    skipped_count: 0,
  };
}

function applyFallbackExclusiveMount(
  input: SkillGroupExclusiveMountInput,
): ApplySkillGroupExclusiveMountResult {
  const preview = buildFallbackExclusiveMountPreview(input);
  const affectedAssetIds = new Set([
    ...preview.keep.map((item) => item.asset_id),
    ...preview.mount.map((item) => item.asset_id),
    ...preview.unmount.map((item) => item.asset_id),
  ]);
  const nextStatuses = getStoredFallbackMountStatuses().filter(
    (status) =>
      status.profile_id !== preview.profile_id ||
      !affectedAssetIds.has(status.asset_id),
  );
  const statuses = [
    ...preview.keep.map((item) =>
      fallbackMountStatus(item.asset_id, preview.profile_id, true),
    ),
    ...preview.mount.map((item) =>
      fallbackMountStatus(item.asset_id, preview.profile_id, true),
    ),
    ...preview.unmount.map((item) =>
      fallbackMountStatus(item.asset_id, preview.profile_id, false),
    ),
  ];

  setStoredFallbackMountStatuses([...nextStatuses, ...statuses]);

  return {
    ...preview,
    statuses,
    errors: [],
  };
}

function compareExclusiveMountItems(
  left: SkillGroupExclusiveMountPreview["keep"][number],
  right: SkillGroupExclusiveMountPreview["keep"][number],
) {
  return (
    left.name.localeCompare(right.name) ||
    left.asset_id.localeCompare(right.asset_id)
  );
}
