import { useEffect, useId, useState, type ReactNode } from "react";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import type { Translator } from "../../i18n/I18nProvider";
import type { ConversationContentCardColorSettings } from "../../store/settings/settingsSchema";
import { isHexColor } from "../../theme/colorValidation";
import {
  conversationCardColor,
  conversationCardLabel,
} from "../conversations/ConversationContentCards";
import {
  normalizeConversationCardGroupKey,
  resolveConversationCardColor,
  stripConversationCardAdapterPrefix,
  useConversationCardKindRegistry,
  type ConversationCardGroup,
} from "../conversations/ConversationCardKindRegistry";

/**
 * Content card color picker.
 *
 * The field set is driven by the fixed Answer skeleton plus the aggregated
 * registry groups instead of a built-in kind list:
 *
 * - `answer` skeleton: always rendered independently from process cards;
 * - `shared` groups: one row per semantic key declared by two or more hosts;
 *   writing the color stores the aggregate `groupKey`, so one edit covers every
 *   host.
 * - `scoped` groups: a single host owns the key; the row is labelled
 *   `<host> · <kind>` and the whole section disappears when nothing is scoped.
 * - historical keys: colors already stored under a legacy host namespace (e.g.
 *   `claude-code.reasoning`) are shown on their aggregate row through
 *   {@link resolveConversationCardColor} inheritance and are never rewritten.
 *   Keys that belong to no group stay editable on their own row.
 */

export function groupKeySet(group: ConversationCardGroup): string[] {
  const keys = [group.groupKey, ...group.memberIds];
  for (const memberId of group.memberIds) {
    keys.push(stripConversationCardAdapterPrefix(memberId));
  }
  return keys.map(normalizeConversationCardGroupKey);
}

function ColorSection({
  children,
  hint,
  title,
}: {
  children: ReactNode;
  hint?: string;
  title: string;
}) {
  return (
    <section className="space-y-2 rounded-2xl border border-theme-card-border/70 bg-theme-card-header/40 p-3">
      <div className="space-y-1">
        <p className="text-label-caps uppercase text-outline">{title}</p>
        {hint ? (
          <p className="text-body-sm text-on-surface-variant">{hint}</p>
        ) : null}
      </div>
      {children}
    </section>
  );
}

function ColorGrid({ children }: { children: ReactNode }) {
  return (
    <div className="grid grid-cols-2 gap-3 max-[900px]:grid-cols-1">
      {children}
    </div>
  );
}

export function ConversationContentCardColorControl({
  onChange,
  t,
  value,
}: {
  onChange: (value: ConversationContentCardColorSettings) => void;
  t: Translator;
  value: ConversationContentCardColorSettings;
}) {
  const { answerCard, groups } = useConversationCardKindRegistry();
  const [draftKind, setDraftKind] = useState("");

  const sharedGroups = groups.filter((group) => group.kind === "shared");
  const scopedGroups = groups.filter((group) => group.kind === "scoped");

  const groupedKeys = new Set<string>([
    normalizeConversationCardGroupKey(answerCard.groupKey),
  ]);
  for (const group of groups) {
    for (const key of groupKeySet(group)) groupedKeys.add(key);
  }

  const historicalKinds = Object.keys(value)
    .filter((key) => !groupedKeys.has(normalizeConversationCardGroupKey(key)))
    .sort((left, right) => left.localeCompare(right));

  function commitGroupColor(group: ConversationCardGroup, color: string) {
    const nextColor = color.trim().toLowerCase();
    const currentColor = resolveConversationCardColor(
      group.groupKey,
      value,
      group,
    );
    if (!isHexColor(nextColor) || nextColor === currentColor) return;

    onChange({ ...value, [group.groupKey]: nextColor });
  }

  function commitKeyColor(key: string, color: string) {
    const nextColor = color.trim().toLowerCase();
    const currentColor = resolveConversationCardColor(key, value);
    if (!isHexColor(nextColor) || nextColor === currentColor) return;

    onChange({ ...value, [key]: nextColor });
  }

  function addHistoricalKind() {
    const kind = draftKind.trim();
    if (!/^[a-z0-9][a-z0-9._-]{0,127}$/.test(kind)) return;
    onChange({ ...value, [kind]: conversationCardColor(kind, value) });
    setDraftKind("");
  }

  return (
    <div className="w-[min(42rem,100%)] space-y-4">
      <ColorSection
        hint={t("settings.conversation.contentCardColorsSkeletonHint")}
        title={t("settings.conversation.contentCardColorsSkeleton")}
      >
        <ColorGrid>
          <ConversationContentCardColorField
            label={conversationCardLabel(answerCard.groupKey, t)}
            onCommit={(color) => commitKeyColor(answerCard.groupKey, color)}
            value={resolveConversationCardColor(answerCard.groupKey, value)}
          />
        </ColorGrid>
      </ColorSection>
      {sharedGroups.length > 0 ? (
        <ColorSection
          hint={t("settings.conversation.contentCardColorsSharedHint")}
          title={t("settings.conversation.contentCardColorsShared")}
        >
          <ColorGrid>
            {sharedGroups.map((group) => (
              <ConversationContentCardColorField
                key={group.groupKey}
                label={group.displayLabel}
                onCommit={(color) => commitGroupColor(group, color)}
                value={resolveConversationCardColor(
                  group.groupKey,
                  value,
                  group,
                )}
              />
            ))}
          </ColorGrid>
        </ColorSection>
      ) : null}
      {scopedGroups.length > 0 ? (
        <ColorSection
          title={t("settings.conversation.contentCardColorsScoped")}
        >
          <ColorGrid>
            {scopedGroups.map((group) => (
              <ConversationContentCardColorField
                key={group.groupKey}
                label={group.displayLabel}
                onCommit={(color) => commitGroupColor(group, color)}
                value={resolveConversationCardColor(
                  group.groupKey,
                  value,
                  group,
                )}
              />
            ))}
          </ColorGrid>
        </ColorSection>
      ) : null}
      {historicalKinds.length > 0 ? (
        <ColorSection
          title={t("settings.conversation.contentCardColorsHistorical")}
        >
          <ColorGrid>
            {historicalKinds.map((kind) => (
              <ConversationContentCardColorField
                key={kind}
                label={conversationCardLabel(kind, t)}
                onCommit={(color) => commitKeyColor(kind, color)}
                value={resolveConversationCardColor(kind, value)}
              />
            ))}
          </ColorGrid>
        </ColorSection>
      ) : null}
      <div className="flex items-center gap-2">
        <Input
          aria-label={t("settings.conversation.addCardKind")}
          onChange={(event) => setDraftKind(event.target.value)}
          onKeyDown={(event) => {
            if (event.key === "Enter") addHistoricalKind();
          }}
          placeholder={t("settings.conversation.cardKindPlaceholder")}
          value={draftKind}
        />
        <Button onClick={addHistoricalKind} type="button" variant="outline">
          {t("settings.conversation.addCardKind")}
        </Button>
      </div>
    </div>
  );
}

export function ConversationContentCardColorField({
  hideLabel = false,
  label,
  onCommit,
  value,
}: {
  hideLabel?: boolean;
  label: string;
  onCommit: (value: string) => void;
  value: string;
}) {
  const textInputId = useId();
  const [draft, setDraft] = useState(value);

  useEffect(() => {
    setDraft(value);
  }, [value]);

  function commitDraft(nextValue: string) {
    if (!isHexColor(nextValue)) {
      setDraft(value);
      return;
    }

    const normalized = nextValue.toLowerCase();
    setDraft(normalized);
    onCommit(normalized);
  }

  return (
    <div className="flex min-w-0 flex-col gap-1">
      <label
        className={
          hideLabel ? "sr-only" : "text-label-caps uppercase text-outline"
        }
        htmlFor={textInputId}
      >
        {label}
      </label>
      <div className="flex h-10 items-center gap-2 rounded-xl border border-theme-control-border bg-theme-control px-2 transition-colors focus-within:border-primary-strong/60">
        <input
          aria-label={label}
          className="size-5 shrink-0 cursor-pointer rounded-full border border-theme-control-border/70 bg-transparent p-0 [&::-webkit-color-swatch-wrapper]:p-0 [&::-webkit-color-swatch]:rounded-full [&::-webkit-color-swatch]:border-0"
          onChange={(event) => commitDraft(event.target.value)}
          type="color"
          value={value}
        />
        <Input
          aria-label={label}
          className="h-auto min-w-0 flex-1 border-0 bg-transparent p-0 font-mono text-code-md focus:border-transparent"
          id={textInputId}
          maxLength={7}
          onBlur={(event) => commitDraft(event.currentTarget.value)}
          onChange={(event) => setDraft(event.target.value.slice(0, 7))}
          onKeyDown={(event) => {
            if (event.key === "Enter") {
              commitDraft(event.currentTarget.value);
              event.currentTarget.blur();
            }
            if (event.key === "Escape") {
              setDraft(value);
              event.currentTarget.blur();
            }
          }}
          value={draft}
        />
      </div>
    </div>
  );
}
