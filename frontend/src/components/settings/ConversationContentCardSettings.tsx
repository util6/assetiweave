import {
  closestCenter,
  DndContext,
  KeyboardSensor,
  PointerSensor,
  useSensor,
  useSensors,
  type DragEndEvent,
} from "@dnd-kit/core";
import {
  arrayMove,
  SortableContext,
  sortableKeyboardCoordinates,
  verticalListSortingStrategy,
} from "@dnd-kit/sortable";
import { RotateCcw } from "lucide-react";
import {
  Fragment,
  useMemo,
  useState,
  type CSSProperties,
  type ReactNode,
} from "react";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import type { Translator } from "../../i18n/I18nProvider";
import type { ConversationPageSettings } from "../../store/settings/settingsSchema";
import {
  CONTENT_CARD_TOOLBAR_LIMIT_MAX,
  CONTENT_CARD_TOOLBAR_LIMIT_MIN,
  mergeConversationCardOrder,
  normalizeContentCardToolbarLimit,
  orderConversationCardGroups,
  setConversationCardDefaultVisibility,
} from "../../store/settings/contentCardPreferences";
import { isHexColor } from "../../theme/colorValidation";
import {
  conversationCardColor,
  conversationCardLabel,
} from "../conversations/ConversationContentCards";
import {
  ConversationCardGroupIcon,
  ConversationCardKindIcon,
  normalizeConversationCardGroupKey,
  resolveConversationCardColor,
  stripConversationCardAdapterPrefix,
  useConversationCardKindRegistry,
  type ConversationCardGroup,
} from "../conversations/ConversationCardKindRegistry";
import { ConversationContentCardColorField } from "./ConversationContentCardColors";
import {
  ConversationContentCardSettingsRow,
  type ConversationContentCardSettingItem,
} from "./ConversationContentCardSettingsRow";

export type ConversationContentCardSettingsValue = Pick<
  ConversationPageSettings,
  | "contentCardColors"
  | "contentCardDefaultVisibility"
  | "contentCardOrder"
  | "contentCardToolbarLimit"
>;

function groupKeySet(group: ConversationCardGroup): string[] {
  const keys = [group.groupKey, ...group.memberIds];
  for (const memberId of group.memberIds) {
    keys.push(stripConversationCardAdapterPrefix(memberId));
  }
  return keys.map(normalizeConversationCardGroupKey);
}

function SettingsSection({
  children,
  hint,
  title,
}: {
  children: ReactNode;
  hint?: string;
  title: string;
}) {
  return (
    <section className="space-y-3 rounded-2xl border border-theme-card-border/70 bg-theme-card-header/40 p-4">
      <div className="space-y-1">
        <h3 className="text-body-md font-semibold text-on-surface">{title}</h3>
        {hint ? (
          <p className="text-body-sm text-on-surface-variant">{hint}</p>
        ) : null}
      </div>
      {children}
    </section>
  );
}

function ToolbarLimitControl({
  label,
  onChange,
  value,
}: {
  label: string;
  onChange: (value: number) => void;
  value: number;
}) {
  const span = CONTENT_CARD_TOOLBAR_LIMIT_MAX - CONTENT_CARD_TOOLBAR_LIMIT_MIN;
  return (
    <div className="flex w-72 items-center gap-3">
      <input
        aria-label={label}
        aria-valuetext={String(value)}
        className="ui-range h-2 min-w-0 flex-1 cursor-pointer appearance-none rounded-full"
        max={CONTENT_CARD_TOOLBAR_LIMIT_MAX}
        min={CONTENT_CARD_TOOLBAR_LIMIT_MIN}
        onChange={(event) =>
          onChange(normalizeContentCardToolbarLimit(Number(event.target.value)))
        }
        step={1}
        type="range"
        value={value}
        style={
          {
            "--range-progress": `${((value - CONTENT_CARD_TOOLBAR_LIMIT_MIN) / span) * 100}%`,
          } as CSSProperties
        }
      />
      <output className="w-12 rounded-xl border border-theme-control-border/70 bg-theme-control/70 px-2 py-1 text-center font-mono text-body-sm text-on-surface shadow-[var(--theme-shadow-control-inset)]">
        {value}
      </output>
    </div>
  );
}

function ToolbarLimitSplitter({ count, t }: { count: number; t: Translator }) {
  const label = t("settings.conversation.contentCardSplitter").replace(
    "{{count}}",
    String(count),
  );
  return (
    <div
      aria-label={label}
      className="flex items-center gap-3 border-y border-dashed border-theme-card-border bg-theme-card-header/30 px-4 py-2 text-body-sm text-on-surface-variant"
      role="separator"
    >
      <span
        aria-hidden="true"
        className="h-px min-w-4 flex-1 border-t border-dashed border-theme-card-border"
      />
      <span>{label}</span>
      <span
        aria-hidden="true"
        className="h-px min-w-4 flex-1 border-t border-dashed border-theme-card-border"
      />
    </div>
  );
}

/**
 * Unified content-card governance panel for global conversation settings.
 *
 * One sortable list covers the fixed Answer skeleton and every registered
 * card group: drag or move up/down/top, edit the aggregate color, and toggle
 * default visibility. The toolbar externally shows the first N registered
 * cards; a dashed separator marks that boundary and N = 0 folds everything
 * into the filter popover. Unregistered historical keys stay in their own
 * color area and are silently preserved by order merges.
 */
export function ConversationContentCardSettings({
  onChange,
  t,
  value,
}: {
  onChange: (next: ConversationContentCardSettingsValue) => void;
  t: Translator;
  value: ConversationContentCardSettingsValue;
}) {
  const { answerCard, groups } = useConversationCardKindRegistry();
  const [draftKind, setDraftKind] = useState("");
  const sensors = useSensors(
    useSensor(PointerSensor, { activationConstraint: { distance: 6 } }),
    useSensor(KeyboardSensor, {
      coordinateGetter: sortableKeyboardCoordinates,
    }),
  );

  const rows = useMemo(() => {
    const answerKey = normalizeConversationCardGroupKey(answerCard.groupKey);
    const answerRow: ConversationContentCardSettingItem = {
      groupKey: answerKey,
      kind: "shared",
      scope: "answer",
      label: conversationCardLabel(answerCard.groupKey, t),
      icon: (
        <ConversationCardKindIcon
          iconHint={answerCard.iconHint}
          kind={answerCard.groupKey}
          renderer={answerCard.renderer}
        />
      ),
    };
    const registered: ConversationContentCardSettingItem[] = [
      answerRow,
      ...groups.map((group) => ({
        groupKey: normalizeConversationCardGroupKey(group.groupKey),
        kind: group.kind,
        scope: group.kind,
        label: group.displayLabel,
        icon: <ConversationCardGroupIcon group={group} />,
        group,
      })),
    ];
    return orderConversationCardGroups(registered, value.contentCardOrder);
  }, [answerCard, groups, t, value.contentCardOrder]);

  const registeredKeys = rows.map((row) => row.groupKey);
  const rowKeys = rows.map((row) => row.groupKey);
  const limit = value.contentCardToolbarLimit;

  const groupedKeys = new Set<string>([
    normalizeConversationCardGroupKey(answerCard.groupKey),
  ]);
  for (const group of groups) {
    for (const key of groupKeySet(group)) groupedKeys.add(key);
  }
  const historicalKinds = Object.keys(value.contentCardColors)
    .filter((key) => !groupedKeys.has(normalizeConversationCardGroupKey(key)))
    .sort((left, right) => left.localeCompare(right));

  function commitOrder(nextKnownOrder: string[]) {
    onChange({
      ...value,
      contentCardOrder: mergeConversationCardOrder(
        value.contentCardOrder,
        nextKnownOrder,
        registeredKeys,
      ),
    });
  }

  function moveRow(index: number, targetIndex: number) {
    if (
      targetIndex < 0 ||
      targetIndex >= rowKeys.length ||
      targetIndex === index
    ) {
      return;
    }
    commitOrder(arrayMove(rowKeys, index, targetIndex));
  }

  function handleDragEnd(event: DragEndEvent) {
    const { active, over } = event;
    if (!over || active.id === over.id) return;
    const oldIndex = rowKeys.indexOf(String(active.id));
    const newIndex = rowKeys.indexOf(String(over.id));
    if (oldIndex < 0 || newIndex < 0) return;
    commitOrder(arrayMove(rowKeys, oldIndex, newIndex));
  }

  function restoreDefaultOrder() {
    onChange({
      ...value,
      contentCardOrder: mergeConversationCardOrder(
        value.contentCardOrder,
        [],
        registeredKeys,
      ),
    });
  }

  function commitRowColor(
    item: ConversationContentCardSettingItem,
    color: string,
  ) {
    const nextColor = color.trim().toLowerCase();
    if (!isHexColor(nextColor)) return;
    const currentColor = resolveConversationCardColor(
      item.groupKey,
      value.contentCardColors,
      item.group,
    );
    if (nextColor === currentColor) return;
    onChange({
      ...value,
      contentCardColors: {
        ...value.contentCardColors,
        [item.groupKey]: nextColor,
      },
    });
  }

  function commitHistoricalColor(key: string, color: string) {
    const nextColor = color.trim().toLowerCase();
    if (!isHexColor(nextColor)) return;
    const currentColor = resolveConversationCardColor(
      key,
      value.contentCardColors,
    );
    if (nextColor === currentColor) return;
    onChange({
      ...value,
      contentCardColors: {
        ...value.contentCardColors,
        [key]: nextColor,
      },
    });
  }

  function changeDefaultVisibility(
    item: ConversationContentCardSettingItem,
    checked: boolean,
  ) {
    onChange({
      ...value,
      contentCardDefaultVisibility: setConversationCardDefaultVisibility(
        value.contentCardDefaultVisibility,
        item.groupKey,
        checked,
      ),
    });
  }

  function addHistoricalKind() {
    const kind = draftKind.trim();
    if (!/^[a-z0-9][a-z0-9._-]{0,127}$/.test(kind)) return;
    onChange({
      ...value,
      contentCardColors: {
        ...value.contentCardColors,
        [kind]: conversationCardColor(kind, value.contentCardColors),
      },
    });
    setDraftKind("");
  }

  return (
    <div className="w-full space-y-4">
      <SettingsSection
        hint={t("settings.conversation.contentCardSettingsHint")}
        title={t("settings.conversation.contentCardSettingsTitle")}
      >
        <div className="flex flex-wrap items-end justify-between gap-4">
          <div className="flex min-w-0 flex-1 flex-col gap-1">
            <span className="text-body-sm font-semibold text-on-surface">
              {t("settings.conversation.contentCardToolbarLimit")}
            </span>
            <ToolbarLimitControl
              label={t("settings.conversation.contentCardToolbarLimit")}
              onChange={(nextLimit) =>
                onChange({
                  ...value,
                  contentCardToolbarLimit:
                    normalizeContentCardToolbarLimit(nextLimit),
                })
              }
              value={limit}
            />
            <p className="text-body-sm text-on-surface-variant">
              {t("settings.conversation.contentCardToolbarLimitHint")}
            </p>
          </div>
          <Button onClick={restoreDefaultOrder} type="button" variant="outline">
            <RotateCcw size={15} />
            <span>
              {t("settings.conversation.contentCardRestoreDefaultOrder")}
            </span>
          </Button>
        </div>
      </SettingsSection>

      <SettingsSection title={t("settings.conversation.contentCardListLabel")}>
        {limit === 0 ? (
          <p
            className="rounded-xl border border-theme-control-border/70 bg-theme-control/60 px-3 py-2 text-body-sm text-on-surface-variant"
            role="note"
          >
            {t("settings.conversation.contentCardToolbarLimitZeroHint")}
          </p>
        ) : null}
        <div
          aria-label={t("settings.conversation.contentCardListLabel")}
          className="overflow-hidden rounded-xl border border-theme-card-border/70 bg-theme-control/30"
          role="list"
        >
          <DndContext
            collisionDetection={closestCenter}
            onDragEnd={handleDragEnd}
            sensors={sensors}
          >
            <SortableContext
              items={rowKeys}
              strategy={verticalListSortingStrategy}
            >
              {rows.map((item, index) => (
                <Fragment key={item.groupKey}>
                  {limit > 0 && rows.length > limit && index === limit ? (
                    <ToolbarLimitSplitter count={limit} t={t} />
                  ) : null}
                  <ConversationContentCardSettingsRow
                    colors={value.contentCardColors}
                    defaultVisibility={value.contentCardDefaultVisibility}
                    index={index}
                    item={item}
                    onColorCommit={commitRowColor}
                    onDefaultVisibilityChange={changeDefaultVisibility}
                    onMoveDown={() => moveRow(index, index + 1)}
                    onMoveTop={() => moveRow(index, 0)}
                    onMoveUp={() => moveRow(index, index - 1)}
                    t={t}
                    total={rows.length}
                  />
                </Fragment>
              ))}
            </SortableContext>
          </DndContext>
        </div>
      </SettingsSection>

      {historicalKinds.length > 0 ? (
        <SettingsSection
          hint={t("settings.conversation.contentCardHistoricalHint")}
          title={t("settings.conversation.contentCardColorsHistorical")}
        >
          <div className="grid grid-cols-2 gap-3 max-[900px]:grid-cols-1">
            {historicalKinds.map((kind) => (
              <ConversationContentCardColorField
                key={kind}
                label={conversationCardLabel(kind, t)}
                onCommit={(color) => commitHistoricalColor(kind, color)}
                value={resolveConversationCardColor(
                  kind,
                  value.contentCardColors,
                )}
              />
            ))}
          </div>
        </SettingsSection>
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
