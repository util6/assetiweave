/**
 * @file Discover configured provider instance homes from T3 Code `settings.json` via `host.fs`.
 */

function joinPath(dir, name) {
  const clean = String(dir || "").replace(/[\\/]+$/, "");
  return clean ? `${clean}/${name}` : name;
}

function readJsonSafe(host, filePath) {
  try {
    const st = host.fs.stat(filePath);
    if (!st || !st.isFile) return null;
    return JSON.parse(host.fs.readText(filePath));
  } catch {
    return null;
  }
}

function resolveAbsoluteHome(host, value) {
  if (typeof value !== "string" || !value.trim()) return null;
  const expanded = host.path.normalize(host.path.expandHome(value.trim()));
  return expanded.startsWith("/") || /^[A-Za-z]:[\\/]/.test(expanded) ? expanded : null;
}

function envValues(entry, envKeys) {
  const out = [];
  if (!Array.isArray(envKeys) || envKeys.length === 0) return out;
  const wanted = new Set(envKeys.map((k) => String(k).toUpperCase()));
  for (const variable of Array.isArray(entry?.environment) ? entry.environment : []) {
    if (wanted.has(String(variable?.name ?? "").toUpperCase())) {
      out.push(variable?.value);
    }
  }
  return out;
}

/**
 * Discover enabled provider instances in `<stateRoot>/settings.json` matching `binding`.
 */
export function discoverProviderInstances(host, stateRoot, binding) {
  if (!stateRoot || !binding) return [];
  const settings = readJsonSafe(host, joinPath(stateRoot, "settings.json"));
  const providerInstances = settings?.providerInstances;
  if (!providerInstances || typeof providerInstances !== "object") return [];

  const driverNames = new Set(
    (binding.driverNames || binding.providerNames || []).map((v) => String(v).toLowerCase()),
  );
  const instanceFilter = Array.isArray(binding.instanceIds) && binding.instanceIds.length > 0
    ? new Set(binding.instanceIds.map((v) => String(v).toLowerCase()))
    : null;
  const results = [];
  const seenKeys = new Set();

  for (const [instanceId, entry] of Object.entries(providerInstances)) {
    if (entry?.enabled === false) continue;
    const entryDriver = String(entry?.driver ?? "").toLowerCase();
    const idLower = String(instanceId).toLowerCase();
    if (!driverNames.has(entryDriver) && !(instanceFilter && instanceFilter.has(idLower))) {
      continue;
    }
    const config = entry?.config ?? {};
    const candidates = [
      config.homePath,
      config.shadowHomePath,
      entry?.homePath,
      entry?.shadowHomePath,
      ...envValues(entry, binding.homeEnvKeys || []),
    ];
    for (const candidate of candidates) {
      const home = resolveAbsoluteHome(host, candidate);
      if (!home) continue;
      const st = host.fs.stat(home);
      if (!st || !st.exists) continue;
      const key = `${instanceId}:${home}`;
      if (seenKeys.has(key)) continue;
      seenKeys.add(key);
      results.push({ instanceId, home, entry });
    }
  }
  return results;
}
