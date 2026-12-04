/* Hermes Skills Marketplace tab: browse, search, preview + security-scan, and install open
   SKILL.md skills directly onto the target Fridae server (paired headless Linux server via
   `machine` or local host when `machine === ""`). */
import { useCallback, useEffect, useMemo, useRef, useState } from "preact/hooks";
import { api } from "../api";
import { at } from "../remote/route";
import { Lens, X } from "../ui/icons";
import "./agents.css";
import type { ServerAgent } from "./agents";

export type MarketSkill = {
  id: string;
  slug: string;
  name: string;
  description: string;
  category: string;
  fridae_category?: string;
  raw_url: string;
  html_url?: string;
  tags?: string[];
  author?: string;
  installed?: boolean;
  source?: string;
};

export type MarketCategory = {
  id: string;
  label: string;
  fridae_category?: string;
  count?: number;
};

export type ScanFinding = {
  kind: string;
  what: string;
};

export type SkillPreviewReply = {
  ok: boolean;
  name?: string;
  description?: string;
  tags?: string[];
  content?: string;
  scan_findings?: ScanFinding[];
  findings?: ScanFinding[];
  safe?: boolean;
  blocked?: boolean;
  error?: string;
};

type MarketplaceInstallReply = {
  ok: boolean;
  name?: string;
  slug?: string;
  scan_findings?: ScanFinding[];
  findings?: ScanFinding[];
  flagged?: boolean;
  blocked?: boolean;
  attached?: boolean;
  attach_error?: string;
  error?: string;
};

type MarketplaceReply = {
  ok: boolean;
  skills?: MarketSkill[];
  categories?: Array<MarketCategory | string>;
  installed_count?: number;
  total_count?: number;
  source?: string;
  error?: string;
};

export type MarketplaceTabProps = {
  machine: string;
  agents: ServerAgent[];
  onSkillsChanged?: () => void;
};

const I = {
  refresh: (
    <svg width="13" height="13" viewBox="0 0 14 14" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
      <path d="M12 7a5 5 0 1 1-1.3-3.4M12 2.5v2.6H9.4" />
    </svg>
  ),
  shieldOk: (
    <svg width="13" height="13" viewBox="0 0 14 14" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
      <path d="M7 1.4L11.8 3.2V6.7C11.8 9.6 9.8 11.7 7 12.6C4.2 11.7 2.2 9.6 2.2 6.7V3.2L7 1.4Z" />
      <path d="M4.8 7.1L6.3 8.6L9.4 5.4" />
    </svg>
  ),
  shieldWarn: (
    <svg width="13" height="13" viewBox="0 0 14 14" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
      <path d="M7 1.4L11.8 3.2V6.7C11.8 9.6 9.8 11.7 7 12.6C4.2 11.7 2.2 9.6 2.2 6.7V3.2L7 1.4Z" />
      <path d="M7 4.7V7.4M7 9.6h.01" />
    </svg>
  ),
  eye: (
    <svg width="12" height="12" viewBox="0 0 14 14" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
      <path d="M1.4 7s2.1-3.6 5.6-3.6S12.6 7 12.6 7s-2.1 3.6-5.6 3.6S1.4 7 1.4 7Z" />
      <circle cx="7" cy="7" r="1.6" />
    </svg>
  ),
  download: (
    <svg width="12" height="12" viewBox="0 0 14 14" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
      <path d="M7 2v7.2M4.3 6.7L7 9.4l2.7-2.7M2.2 11.5h9.6" />
    </svg>
  ),
  copy: (
    <svg width="12" height="12" viewBox="0 0 14 14" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
      <rect x="4.5" y="4.5" width="7.5" height="7.5" rx="1.4" />
      <path d="M9.5 4.5V2.8A1.3 1.3 0 0 0 8.2 1.5H2.8A1.3 1.3 0 0 0 1.5 2.8v5.4a1.3 1.3 0 0 0 1.3 1.3h1.7" />
    </svg>
  ),
  check: (
    <svg width="12" height="12" viewBox="0 0 14 14" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
      <path d="M2.5 7.3L5.6 10.4L11.5 3.6" />
    </svg>
  ),
  pkg: (
    <svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
      <path d="M8 1.8L13.5 4.8v6.4L8 14.2 2.5 11.2V4.8L8 1.8Z" />
      <path d="M2.5 4.8L8 7.8l5.5-3M8 7.8v6.4" />
    </svg>
  ),
};

const HARD_BLOCK_BANNER_TEXT =
  "Blocked by Fridae security scan (secret or exfiltration pattern detected). Cannot be overridden.";

function formatCategoryLabel(cat: unknown): string {
  if (typeof cat !== "string") {
    if (cat && typeof cat === "object") {
      const obj = cat as { label?: unknown; id?: unknown };
      if (typeof obj.label === "string" && obj.label.trim()) return obj.label;
      if (typeof obj.id === "string") return formatCategoryLabel(obj.id);
    }
    return "All";
  }
  if (!cat || cat === "all") return "All";
  return cat
    .split(/[-_]+/)
    .filter(Boolean)
    .map((w) => (w.toLowerCase() === "ai" ? "AI" : w.charAt(0).toUpperCase() + w.slice(1)))
    .join(" ");
}

function normalizeCategories(raw: unknown): MarketCategory[] {
  if (!Array.isArray(raw)) return [];
  const seen = new Set<string>();
  const out: MarketCategory[] = [];
  for (const item of raw) {
    let cat: MarketCategory | null = null;
    if (typeof item === "string") {
      const id = item.trim();
      if (id) cat = { id, label: formatCategoryLabel(id) };
    } else if (item && typeof item === "object") {
      const obj = item as {
        id?: unknown;
        label?: unknown;
        fridae_category?: unknown;
        count?: unknown;
      };
      const id =
        typeof obj.id === "string"
          ? obj.id.trim()
          : typeof obj.label === "string"
            ? obj.label.trim()
            : "";
      if (id) {
        const label =
          typeof obj.label === "string" && obj.label.trim()
            ? obj.label.trim()
            : formatCategoryLabel(id);
        cat = {
          id,
          label,
          fridae_category:
            typeof obj.fridae_category === "string" ? obj.fridae_category : undefined,
          count: typeof obj.count === "number" ? obj.count : undefined,
        };
      }
    }
    if (!cat || cat.id.toLowerCase() === "all" || seen.has(cat.id)) continue;
    seen.add(cat.id);
    out.push(cat);
  }
  return out;
}

function extractFindings(r: unknown): ScanFinding[] {
  if (!r || typeof r !== "object") return [];
  const obj = r as { scan_findings?: unknown; findings?: unknown };
  if (Array.isArray(obj.scan_findings)) return obj.scan_findings as ScanFinding[];
  if (Array.isArray(obj.findings)) return obj.findings as ScanFinding[];
  return [];
}

function hasHardBlockFinding(findings: ScanFinding[]): boolean {
  return findings.some((f) => !!f && (f.kind === "secret" || f.kind === "exfil"));
}

async function copyText(text: string): Promise<boolean> {
  try {
    if (navigator.clipboard && typeof navigator.clipboard.writeText === "function") {
      await navigator.clipboard.writeText(text);
      return true;
    }
  } catch {
    /* fallback below */
  }
  try {
    const ta = document.createElement("textarea");
    ta.value = text;
    ta.style.position = "fixed";
    ta.style.opacity = "0";
    document.body.appendChild(ta);
    ta.select();
    const ok = document.execCommand("copy");
    document.body.removeChild(ta);
    return ok;
  } catch {
    return false;
  }
}

export function MarketplaceTab({ machine, agents, onSkillsChanged }: MarketplaceTabProps) {
  const [skills, setSkills] = useState<MarketSkill[]>([]);
  const [categories, setCategories] = useState<MarketCategory[]>([]);
  const [installedCount, setInstalledCount] = useState(0);
  const [totalCount, setTotalCount] = useState(0);
  const [source, setSource] = useState("");

  const [query, setQuery] = useState("");
  const [debouncedQuery, setDebouncedQuery] = useState("");
  const [category, setCategory] = useState("all");
  const [installedOnly, setInstalledOnly] = useState(false);

  const [loading, setLoading] = useState(false);
  const [refreshing, setRefreshing] = useState(false);
  const [loadErr, setLoadErr] = useState("");
  const [actionErr, setActionErr] = useState("");
  const [actionWarn, setActionWarn] = useState("");
  const [actionNotice, setActionNotice] = useState("");

  /* Install from GitHub / URL bar */
  const [urlSpec, setUrlSpec] = useState("");
  const [urlAgentId, setUrlAgentId] = useState("");
  const [urlBusy, setUrlBusy] = useState(false);
  const [urlErr, setUrlErr] = useState("");
  const [urlFlagged, setUrlFlagged] = useState<{
    spec: string;
    findings: ScanFinding[];
    blocked: boolean;
  } | null>(null);

  /* Per-card optional agent attachment & pending flags */
  const [cardAgents, setCardAgents] = useState<Record<string, string>>({});
  const [pendingKeys, setPendingKeys] = useState<Record<string, boolean>>({});

  /* Preview & Security Scan Drawer / Modal */
  const [previewSkill, setPreviewSkill] = useState<MarketSkill | null>(null);
  const [previewLoading, setPreviewLoading] = useState(false);
  const [previewData, setPreviewData] = useState<SkillPreviewReply | null>(null);
  const [previewErr, setPreviewErr] = useState("");
  const [previewAgentId, setPreviewAgentId] = useState("");
  const [previewBusy, setPreviewBusy] = useState(false);
  const [copiedContent, setCopiedContent] = useState(false);

  const reqSeqRef = useRef(0);

  /* Debounce search query for server filtering */
  useEffect(() => {
    const id = window.setTimeout(() => setDebouncedQuery(query.trim()), 200);
    return () => window.clearTimeout(id);
  }, [query]);

  /* Reset machine-scoped transient state when switching paired server */
  useEffect(() => {
    setPreviewSkill(null);
    setPreviewData(null);
    setPreviewErr("");
    setUrlFlagged(null);
    setUrlErr("");
    setActionErr("");
    setActionWarn("");
    setActionNotice("");
    setCardAgents({});
  }, [machine]);

  const fetchCatalog = useCallback(
    async (opts?: { q?: string; cat?: string; forceRefresh?: boolean }) => {
      const seq = ++reqSeqRef.current;
      const q = opts?.q !== undefined ? opts.q : debouncedQuery;
      const cat = opts?.cat !== undefined ? opts.cat : category;
      const params = new URLSearchParams();
      if (q) params.set("q", q);
      if (cat && cat !== "all") params.set("category", cat);
      if (opts?.forceRefresh) params.set("refresh", "1");
      const qs = params.toString() ? `?${params.toString()}` : "";

      setLoading(true);
      setLoadErr("");
      try {
        const r = (await api(at(machine, "/api/marketplace") + qs)) as MarketplaceReply | null;
        if (seq !== reqSeqRef.current) return;
        if (!r || r.ok === false) {
          setLoadErr((r && r.error) || "Could not load Hermes Skills Marketplace.");
          return;
        }
        const list = Array.isArray(r.skills) ? r.skills : [];
        setSkills(list);
        const normalizedCats = normalizeCategories(r.categories);
        if (normalizedCats.length > 0) {
          setCategories(normalizedCats);
        } else {
          const counts = new Map<string, number>();
          for (const s of list) {
            if (typeof s.category === "string" && s.category.trim()) {
              const id = s.category.trim();
              counts.set(id, (counts.get(id) || 0) + 1);
            }
          }
          const derived: MarketCategory[] = Array.from(counts.entries()).map(([id, count]) => ({
            id,
            label: formatCategoryLabel(id),
            count,
          }));
          if (derived.length > 0) setCategories(derived);
        }
        setInstalledCount(
          typeof r.installed_count === "number"
            ? r.installed_count
            : list.filter((s) => s.installed).length
        );
        setTotalCount(typeof r.total_count === "number" ? r.total_count : list.length);
        setSource(r.source || "");
      } catch {
        if (seq !== reqSeqRef.current) return;
        setLoadErr("Could not reach server for skills marketplace.");
      } finally {
        if (seq === reqSeqRef.current) setLoading(false);
      }
    },
    [machine, debouncedQuery, category]
  );

  useEffect(() => {
    void fetchCatalog();
  }, [fetchCatalog]);

  /* Close preview modal on Escape */
  useEffect(() => {
    if (!previewSkill) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") setPreviewSkill(null);
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [previewSkill]);

  const postMarketplace = async (payload: Record<string, unknown>): Promise<any> => {
    try {
      const r = await api(at(machine, "/api/marketplace"), payload);
      return r || { ok: false, error: "Could not reach server." };
    } catch {
      return { ok: false, error: "Could not reach server." };
    }
  };

  const handleRefreshCatalog = async () => {
    setRefreshing(true);
    setActionErr("");
    setActionWarn("");
    setActionNotice("");
    try {
      const r = await postMarketplace({ action: "refresh" });
      if (r && r.ok === false) {
        await fetchCatalog({ forceRefresh: true });
      } else {
        await fetchCatalog();
      }
      setActionNotice("Catalog refreshed.");
    } finally {
      setRefreshing(false);
    }
  };

  const openPreview = async (
    skill: MarketSkill,
    initialFindings?: ScanFinding[],
    initialBlocked = false
  ) => {
    setPreviewSkill(skill);
    setPreviewAgentId(cardAgents[skill.slug] || "");
    setPreviewErr("");
    setCopiedContent(false);
    const seedBlocked = initialBlocked || (initialFindings ? hasHardBlockFinding(initialFindings) : false);
    setPreviewData(
      initialFindings || seedBlocked
        ? {
            ok: true,
            name: skill.name,
            description: skill.description,
            tags: skill.tags,
            scan_findings: initialFindings || [],
            blocked: seedBlocked,
            safe: !seedBlocked && (!initialFindings || initialFindings.length === 0),
          }
        : null
    );
    setPreviewLoading(true);
    try {
      const r = (await postMarketplace({
        action: "preview",
        raw_url: skill.raw_url,
      })) as SkillPreviewReply;
      const findings = extractFindings(r);
      const blocked = r?.blocked === true || seedBlocked || hasHardBlockFinding(findings);
      if (!r || r.ok === false) {
        if (findings.length > 0 || blocked) {
          setPreviewData((cur) => ({
            ...(cur || { ok: false }),
            ...r,
            scan_findings: findings.length > 0 ? findings : cur?.scan_findings || [],
            blocked,
            safe: false,
          }));
        } else {
          setPreviewErr((r && r.error) || "Could not fetch SKILL.md preview.");
        }
        return;
      }
      const mergedFindings =
        findings.length > 0 ? findings : initialFindings || [];
      setPreviewData({
        ...r,
        scan_findings: mergedFindings,
        blocked,
        safe: !blocked && r.safe !== false && mergedFindings.length === 0,
      });
    } finally {
      setPreviewLoading(false);
    }
  };

  const installSkill = async (
    skill: MarketSkill,
    opts?: { allowFlagged?: boolean; attachAgentId?: string; fromModal?: boolean }
  ) => {
    const key = skill.slug || skill.id;
    const attach =
      opts?.attachAgentId !== undefined ? opts.attachAgentId : cardAgents[skill.slug] || "";
    if (opts?.fromModal) setPreviewBusy(true);
    else setPendingKeys((p) => ({ ...p, [key]: true }));
    setActionErr("");
    setActionWarn("");
    setActionNotice("");

    try {
      const payload: Record<string, unknown> = {
        action: "install",
        id: skill.id,
        slug: skill.slug,
        fridae_category: skill.fridae_category || skill.category,
        raw_url: skill.raw_url,
      };
      if (opts?.allowFlagged) payload.allow_flagged = true;
      if (attach) payload.attach_agent_id = attach;

      const r = (await postMarketplace(payload)) as MarketplaceInstallReply;
      if (!r.ok) {
        const findings = extractFindings(r);
        const blocked = r.blocked === true || hasHardBlockFinding(findings);
        if (findings.length > 0 || r.flagged || blocked) {
          /* Surface security findings in the preview drawer so user can inspect before overriding */
          if (!opts?.fromModal) {
            void openPreview(skill, findings, blocked);
          } else {
            setPreviewData((cur) => ({
              ...(cur || { ok: true }),
              scan_findings: findings.length > 0 ? findings : cur?.scan_findings || [],
              blocked: blocked || cur?.blocked === true,
              safe: false,
            }));
          }
          setActionErr(
            blocked
              ? r.error || HARD_BLOCK_BANNER_TEXT
              : r.error || "Security scan flagged this skill. Review the findings before installing."
          );
          return;
        }
        setActionErr(r.error || `Could not install "${skill.name}".`);
        return;
      }

      const attachedName = attach
        ? agents.find((a) => a.id === attach)?.name || attach
        : "";
      if (attach && r.attached === false) {
        setActionWarn(
          `Installed skill, but could not attach to agent: ${r.attach_error || "unknown error"}`
        );
      } else {
        setActionNotice(
          attachedName
            ? `Installed "${skill.name}" and attached it to ${attachedName}.`
            : `Installed "${skill.name}" to server skill library.`
        );
      }
      setSkills((cur) => cur.map((s) => (s.slug === skill.slug ? { ...s, installed: true } : s)));
      setPreviewSkill((cur) => (cur && cur.slug === skill.slug ? { ...cur, installed: true } : cur));
      onSkillsChanged?.();
      await fetchCatalog();
    } finally {
      if (opts?.fromModal) setPreviewBusy(false);
      else {
        setPendingKeys((p) => {
          const next = { ...p };
          delete next[key];
          return next;
        });
      }
    }
  };

  const uninstallSkill = async (skill: MarketSkill, fromModal = false) => {
    const key = skill.slug || skill.id;
    if (fromModal) setPreviewBusy(true);
    else setPendingKeys((p) => ({ ...p, [key]: true }));
    setActionErr("");
    setActionWarn("");
    setActionNotice("");
    try {
      const r = await postMarketplace({ action: "uninstall", slug: skill.slug });
      if (!r.ok) {
        setActionErr(r.error || `Could not uninstall "${skill.name}".`);
        return;
      }
      setActionNotice(`Uninstalled "${skill.name}".`);
      setSkills((cur) => cur.map((s) => (s.slug === skill.slug ? { ...s, installed: false } : s)));
      setPreviewSkill((cur) => (cur && cur.slug === skill.slug ? { ...cur, installed: false } : cur));
      onSkillsChanged?.();
      await fetchCatalog();
    } finally {
      if (fromModal) setPreviewBusy(false);
      else {
        setPendingKeys((p) => {
          const next = { ...p };
          delete next[key];
          return next;
        });
      }
    }
  };

  const handleInstallUrl = async (e?: Event, allowFlagged = false) => {
    if (e) e.preventDefault();
    setUrlErr("");
    setActionErr("");
    setActionWarn("");
    setActionNotice("");
    const spec = (allowFlagged && urlFlagged ? urlFlagged.spec : urlSpec).trim();
    if (!spec) {
      setUrlErr("Enter a GitHub path (owner/repo/path) or a raw SKILL.md URL.");
      return;
    }
    setUrlBusy(true);
    try {
      const payload: Record<string, unknown> = {
        action: "install_url",
        spec,
      };
      if (allowFlagged) payload.allow_flagged = true;
      if (urlAgentId) payload.attach_agent_id = urlAgentId;

      const r = (await postMarketplace(payload)) as MarketplaceInstallReply;
      if (!r.ok) {
        const findings = extractFindings(r);
        const blocked = r.blocked === true || hasHardBlockFinding(findings);
        if (findings.length > 0 || r.flagged || blocked) {
          setUrlFlagged({ spec, findings, blocked });
          setUrlErr(
            blocked
              ? r.error || HARD_BLOCK_BANNER_TEXT
              : r.error || "Security scan flagged potential risks in this SKILL.md."
          );
          return;
        }
        setUrlErr(r.error || "Could not install skill from URL.");
        return;
      }

      const installedName = r.name || r.slug || spec;
      const attachedName = urlAgentId
        ? agents.find((a) => a.id === urlAgentId)?.name || urlAgentId
        : "";
      setUrlSpec("");
      setUrlFlagged(null);
      if (urlAgentId && r.attached === false) {
        setActionWarn(
          `Installed skill, but could not attach to agent: ${r.attach_error || "unknown error"}`
        );
      } else {
        setActionNotice(
          attachedName
            ? `Installed "${installedName}" and attached it to ${attachedName}.`
            : `Installed "${installedName}" from URL.`
        );
      }
      onSkillsChanged?.();
      await fetchCatalog();
    } finally {
      setUrlBusy(false);
    }
  };

  const visibleSkills = useMemo(() => {
    if (!installedOnly) return skills;
    return skills.filter((s) => !!s.installed);
  }, [skills, installedOnly]);

  const previewFindings = previewData ? extractFindings(previewData) : [];
  const previewBlocked =
    previewData !== null &&
    (previewData.blocked === true || hasHardBlockFinding(previewFindings));
  const previewSafe =
    previewData !== null
      ? !previewBlocked && previewData.safe !== false && previewFindings.length === 0
      : null;

  return (
    <div class="mp-wrap">
      {/* Header */}
      <div class="ag-head">
        <div class="st-title">
          <h1>Hermes Skills Marketplace</h1>
          <p>
            Browse and install open <code>SKILL.md</code> packages compatible with Hermes &amp; Agent Skills. Every skill passes Fridae&apos;s automatic security scan before install.
          </p>
        </div>
        <div class="ag-head-acts">
          <span class="ag-chip-meta is-mono">
            {installedCount} installed{totalCount > 0 ? ` · ${totalCount} available` : ""}
          </span>
          <button
            type="button"
            class="pill sm quiet"
            disabled={refreshing || loading}
            onClick={() => void handleRefreshCatalog()}
          >
            {I.refresh}
            <span>{refreshing ? "Refreshing…" : "Refresh catalog"}</span>
          </button>
        </div>
      </div>

      {loadErr && (
        <div class="ag-err-banner" role="alert">
          {loadErr}
        </div>
      )}
      {actionErr && (
        <div class="ag-err-banner" role="alert">
          {actionErr}
        </div>
      )}
      {actionWarn && (
        <div class="hk-warn-banner" role="status">
          {actionWarn}
        </div>
      )}
      {actionNotice && (
        <div class="ag-ok-banner" role="status">
          {actionNotice}
        </div>
      )}

      {/* Compact Install from GitHub / URL bar */}
      <form class="sg mp-url-bar" onSubmit={(e) => void handleInstallUrl(e, false)}>
        <div class="mp-url-head">
          <span class="mp-url-title">Install from GitHub / URL</span>
          {source && <span class="ag-hint">Catalog source: {source}</span>}
        </div>
        <div class="mp-url-row">
          <input
            type="text"
            class="field ag-mono-in mp-url-in"
            placeholder="owner/repo/path/to/skill or https://raw.githubusercontent.com/.../SKILL.md"
            aria-label="GitHub path or raw SKILL.md URL"
            value={urlSpec}
            onInput={(e) => {
              setUrlSpec((e.target as HTMLInputElement).value);
              if (urlFlagged) setUrlFlagged(null);
            }}
          />
          {agents.length > 0 && (
            <select
              class="r-sel mp-url-agent"
              aria-label="Attach installed skill to agent"
              value={urlAgentId}
              onChange={(e) => setUrlAgentId((e.target as HTMLSelectElement).value)}
            >
              <option value="">Attach to agent (optional)</option>
              {agents.map((a) => (
                <option key={a.id} value={a.id}>
                  Attach: {a.name}
                </option>
              ))}
            </select>
          )}
          <button type="submit" class="pill sm main" disabled={urlBusy || !urlSpec.trim()}>
            {I.download}
            <span>{urlBusy ? "Installing…" : "Install"}</span>
          </button>
        </div>

        {urlErr && (
          <div class="mp-url-err" role="alert">
            <span>{urlErr}</span>
          </div>
        )}

        {urlFlagged && (
          <div class={urlFlagged.blocked ? "ag-err-banner" : "mp-flag-box"} role="alert">
            <div class="mp-flag-head">
              {urlFlagged.blocked ? (
                <span class="ag-badge is-err">
                  {I.shieldWarn}
                  <span>Blocked by security scan</span>
                </span>
              ) : (
                <span class="ag-badge warn">
                  {I.shieldWarn}
                  <span>
                    {urlFlagged.findings.length > 0
                      ? `${urlFlagged.findings.length} scan warning${urlFlagged.findings.length === 1 ? "" : "s"}`
                      : "Flagged by security scan"}
                  </span>
                </span>
              )}
              <div class="mp-flag-acts">
                {!urlFlagged.blocked && (
                  <button
                    type="button"
                    class="pill sm ag-danger-btn"
                    disabled={urlBusy}
                    onClick={() => void handleInstallUrl(undefined, true)}
                  >
                    {urlBusy ? "Installing…" : "Install anyway (allow flagged)"}
                  </button>
                )}
                <button
                  type="button"
                  class="pill sm quiet"
                  onClick={() => {
                    setUrlFlagged(null);
                    setUrlErr("");
                  }}
                >
                  {urlFlagged.blocked ? "Dismiss" : "Cancel"}
                </button>
              </div>
            </div>
            {urlFlagged.blocked && (
              <p style="margin: 6px 0 0; font-size: 12.5px; line-height: 1.45;">
                {HARD_BLOCK_BANNER_TEXT}
              </p>
            )}
            {urlFlagged.findings.length > 0 && (
              <ul class="mp-findings-list" style={urlFlagged.blocked ? "margin-top: 8px;" : undefined}>
                {urlFlagged.findings.map((f, idx) => (
                  <li key={idx}>
                    <code>{f.kind}</code>
                    <span>{f.what}</span>
                  </li>
                ))}
              </ul>
            )}
          </div>
        )}
      </form>

      {/* Search + Category filter pills */}
      <div class="mp-controls">
        <div class="mp-search-row">
          <div class="mp-search-box">
            <span class="mp-search-ico">{Lens}</span>
            <input
              type="search"
              class="field mp-search-in"
              placeholder="Search skills by name, capability, or tag…"
              aria-label="Search marketplace skills"
              value={query}
              onInput={(e) => setQuery((e.target as HTMLInputElement).value)}
            />
            {query && (
              <button
                type="button"
                class="mp-search-clear"
                aria-label="Clear search"
                onClick={() => setQuery("")}
              >
                {X}
              </button>
            )}
          </div>
          <button
            type="button"
            class={"tq-filter-btn" + (installedOnly ? " on" : "")}
            aria-pressed={installedOnly ? "true" : "false"}
            onClick={() => setInstalledOnly((v) => !v)}
          >
            <span>Installed only</span>
            <span class="tq-filter-n">{installedCount}</span>
          </button>
        </div>

        <div class="mp-cats" role="tablist" aria-label="Skill categories">
          <button
            type="button"
            role="tab"
            aria-selected={category === "all" ? "true" : "false"}
            class={"mp-cat-pill" + (category === "all" ? " on" : "")}
            onClick={() => setCategory("all")}
          >
            All
          </button>
          {categories.map((cat) => (
            <button
              key={cat.id}
              type="button"
              role="tab"
              aria-selected={category === cat.id ? "true" : "false"}
              class={"mp-cat-pill" + (category === cat.id ? " on" : "")}
              onClick={() => setCategory(cat.id)}
            >
              <span>{cat.label || formatCategoryLabel(cat.id)}</span>
              {typeof cat.count === "number" && (
                <span class="tq-filter-n" style="margin-left: 5px; color: inherit; opacity: 0.72;">
                  {cat.count}
                </span>
              )}
            </button>
          ))}
        </div>
      </div>

      {/* Responsive Skill Card Grid */}
      {loading && skills.length === 0 ? (
        <div class="tq-empty">Loading skills catalog…</div>
      ) : visibleSkills.length === 0 ? (
        <div class="ag-empty">
          <span class="ag-empty-ico">{I.pkg}</span>
          <h2>{installedOnly ? "No installed marketplace skills match" : "No skills found"}</h2>
          <p>
            {query || category !== "all" || installedOnly
              ? "Try clearing your search filter or switching back to All categories."
              : "Click Refresh catalog or paste a GitHub SKILL.md path above to install directly."}
          </p>
          {(query || category !== "all" || installedOnly) && (
            <div class="ag-empty-acts">
              <button
                type="button"
                class="pill sm quiet"
                onClick={() => {
                  setQuery("");
                  setCategory("all");
                  setInstalledOnly(false);
                }}
              >
                Reset filters
              </button>
            </div>
          )}
        </div>
      ) : (
        <div class="mp-grid">
          {visibleSkills.map((skill) => {
            const busy = !!pendingKeys[skill.slug || skill.id];
            const attachedAgent = cardAgents[skill.slug] || "";
            return (
              <article
                key={skill.id || skill.slug}
                class={"mp-card" + (skill.installed ? " is-installed" : "")}
              >
                <div class="mp-card-head">
                  <div class="mp-card-titles">
                    <h3>{skill.name}</h3>
                    <div class="mp-card-badges">
                      <span class="ag-badge">{formatCategoryLabel(skill.category)}</span>
                      {skill.installed && (
                        <span class="ag-badge ok">
                          {I.check}
                          <span>Installed</span>
                        </span>
                      )}
                    </div>
                  </div>
                </div>

                <p class="mp-card-desc">
                  {skill.description || "Open SKILL.md capability package."}
                </p>

                {skill.tags && skill.tags.length > 0 && (
                  <div class="mp-card-tags">
                    {skill.tags.slice(0, 4).map((t) => (
                      <span key={t} class="ag-chip-meta is-mono">
                        {t}
                      </span>
                    ))}
                  </div>
                )}

                <div class="mp-card-foot">
                  {!skill.installed && agents.length > 0 && (
                    <select
                      class="r-sel mp-card-agent"
                      aria-label={`Attach ${skill.name} to agent on install`}
                      value={attachedAgent}
                      disabled={busy}
                      onChange={(e) =>
                        setCardAgents((cur) => ({
                          ...cur,
                          [skill.slug]: (e.target as HTMLSelectElement).value,
                        }))
                      }
                    >
                      <option value="">Server library</option>
                      {agents.map((a) => (
                        <option key={a.id} value={a.id}>
                          + {a.name}
                        </option>
                      ))}
                    </select>
                  )}

                  <div class="mp-card-btns">
                    <button
                      type="button"
                      class="pill sm quiet"
                      onClick={() => void openPreview(skill)}
                    >
                      {I.eye}
                      <span>Preview</span>
                    </button>
                    {skill.installed ? (
                      <button
                        type="button"
                        class="pill sm ag-danger-btn"
                        disabled={busy}
                        onClick={() => void uninstallSkill(skill)}
                      >
                        {busy ? "Removing…" : "Uninstall"}
                      </button>
                    ) : (
                      <button
                        type="button"
                        class="pill sm main"
                        disabled={busy}
                        onClick={() => void installSkill(skill)}
                      >
                        {I.download}
                        <span>{busy ? "Installing…" : "Install"}</span>
                      </button>
                    )}
                  </div>
                </div>
              </article>
            );
          })}
        </div>
      )}

      {/* ====================================================================
          INLINE PREVIEW & SECURITY SCAN MODAL / DRAWER
         ==================================================================== */}
      {previewSkill && (
        <div
          class="mp-modal-bg"
          role="presentation"
          onClick={(e) => {
            if (e.target === e.currentTarget) setPreviewSkill(null);
          }}
        >
          <div
            class="mp-modal"
            role="dialog"
            aria-modal="true"
            aria-labelledby="mp-modal-title"
          >
            <header class="mp-modal-head">
              <div class="mp-modal-title-wrap">
                <h2 id="mp-modal-title">{previewData?.name || previewSkill.name}</h2>
                <div class="mp-card-badges">
                  <span class="ag-badge">{formatCategoryLabel(previewSkill.category)}</span>
                  <span class="ag-chip-meta is-mono">{previewSkill.slug}</span>
                  {previewSkill.installed && (
                    <span class="ag-badge ok">
                      {I.check}
                      <span>Installed</span>
                    </span>
                  )}
                </div>
              </div>
              <button
                type="button"
                class="pill sm quiet"
                aria-label="Close skill preview"
                onClick={() => setPreviewSkill(null)}
              >
                {X}
              </button>
            </header>

            <div class="mp-modal-body">
              <p class="mp-modal-desc">
                {previewData?.description || previewSkill.description || "No description provided."}
              </p>

              {(previewData?.tags || previewSkill.tags || []).length > 0 && (
                <div class="mp-card-tags">
                  {(previewData?.tags || previewSkill.tags || []).map((t) => (
                    <span key={t} class="ag-chip-meta is-mono">
                      {t}
                    </span>
                  ))}
                </div>
              )}

              {/* Security Scan Status */}
              <section class="mp-scan-box" aria-label="Security scan result">
                <div class="mp-scan-head">
                  <span class="mp-scan-lbl">Fridae Security Scan</span>
                  {previewLoading ? (
                    <span class="ag-badge">Scanning SKILL.md…</span>
                  ) : previewBlocked ? (
                    <span class="ag-badge is-err">
                      {I.shieldWarn}
                      <span>Blocked</span>
                    </span>
                  ) : previewSafe === true ? (
                    <span class="ag-badge ok">
                      {I.shieldOk}
                      <span>Verified clean</span>
                    </span>
                  ) : previewSafe === false ? (
                    <span class="ag-badge warn">
                      {I.shieldWarn}
                      <span>
                        {previewFindings.length} warning{previewFindings.length === 1 ? "" : "s"}
                      </span>
                    </span>
                  ) : null}
                </div>

                {previewErr ? (
                  <div class="ag-err-banner" role="alert">
                    {previewErr}
                  </div>
                ) : previewLoading ? (
                  <p class="ag-hint">
                    Fetching raw <code>SKILL.md</code> and scanning for prompt injection, hidden instructions, or unsafe shell commands…
                  </p>
                ) : previewBlocked ? (
                  <>
                    <div class="ag-err-banner" role="alert">
                      {HARD_BLOCK_BANNER_TEXT}
                    </div>
                    {previewFindings.length > 0 && (
                      <ul class="mp-findings-list">
                        {previewFindings.map((f, idx) => (
                          <li key={idx}>
                            <code>{f.kind}</code>
                            <span>{f.what}</span>
                          </li>
                        ))}
                      </ul>
                    )}
                  </>
                ) : previewSafe === true ? (
                  <p class="ag-hint">
                    No suspicious instructions, obfuscated payloads, or unsafe shell directives were found by Fridae&apos;s static scanner.
                  </p>
                ) : previewSafe === false ? (
                  <>
                    <p class="mp-scan-warn-txt">
                      Review each flagged pattern carefully before installing this skill onto your server.
                    </p>
                    {previewFindings.length > 0 && (
                      <ul class="mp-findings-list">
                        {previewFindings.map((f, idx) => (
                          <li key={idx}>
                            <code>{f.kind}</code>
                            <span>{f.what}</span>
                          </li>
                        ))}
                      </ul>
                    )}
                  </>
                ) : null}
              </section>

              {/* Raw SKILL.md Content */}
              <section class="mp-raw-sec">
                <div class="mp-raw-head">
                  <span class="mp-scan-lbl">SKILL.md preview</span>
                  {previewData?.content && (
                    <button
                      type="button"
                      class="pill sm quiet"
                      onClick={() => {
                        void copyText(previewData.content || "").then((ok) => {
                          if (ok) {
                            setCopiedContent(true);
                            window.setTimeout(() => setCopiedContent(false), 1600);
                          }
                        });
                      }}
                    >
                      {copiedContent ? I.check : I.copy}
                      <span>{copiedContent ? "Copied" : "Copy SKILL.md"}</span>
                    </button>
                  )}
                </div>
                <pre class="mp-code">
                  {previewLoading
                    ? "Loading SKILL.md…"
                    : previewData?.content || "Preview unavailable."}
                </pre>
              </section>
            </div>

            <footer class="mp-modal-foot">
              {!previewSkill.installed && agents.length > 0 && (
                <select
                  class="r-sel mp-modal-agent"
                  aria-label="Attach skill to agent on install"
                  value={previewAgentId}
                  disabled={previewBusy || previewBlocked}
                  onChange={(e) => setPreviewAgentId((e.target as HTMLSelectElement).value)}
                >
                  <option value="">Install to server library only</option>
                  {agents.map((a) => (
                    <option key={a.id} value={a.id}>
                      Attach to agent: {a.name}
                    </option>
                  ))}
                </select>
              )}

              <div class="mp-modal-acts">
                <button
                  type="button"
                  class="pill sm quiet"
                  onClick={() => setPreviewSkill(null)}
                >
                  Close
                </button>
                {previewSkill.installed ? (
                  <button
                    type="button"
                    class="pill sm ag-danger-btn"
                    disabled={previewBusy}
                    onClick={() => void uninstallSkill(previewSkill, true)}
                  >
                    {previewBusy ? "Removing…" : "Uninstall"}
                  </button>
                ) : previewBlocked ? (
                  <button
                    type="button"
                    class="pill sm ag-danger-btn"
                    disabled
                    title={HARD_BLOCK_BANNER_TEXT}
                  >
                    {I.shieldWarn}
                    <span>Install blocked</span>
                  </button>
                ) : previewSafe === false ? (
                  <button
                    type="button"
                    class="pill sm ag-danger-btn"
                    disabled={previewBusy || previewLoading}
                    onClick={() =>
                      void installSkill(previewSkill, {
                        allowFlagged: true,
                        attachAgentId: previewAgentId,
                        fromModal: true,
                      })
                    }
                  >
                    {I.shieldWarn}
                    <span>{previewBusy ? "Installing…" : "Install anyway (allow flagged)"}</span>
                  </button>
                ) : (
                  <button
                    type="button"
                    class="pill sm main"
                    disabled={previewBusy || previewLoading}
                    onClick={() =>
                      void installSkill(previewSkill, {
                        allowFlagged: false,
                        attachAgentId: previewAgentId,
                        fromModal: true,
                      })
                    }
                  >
                    {I.download}
                    <span>{previewBusy ? "Installing…" : "Install to server"}</span>
                  </button>
                )}
              </div>
            </footer>
          </div>
        </div>
      )}
    </div>
  );
}
