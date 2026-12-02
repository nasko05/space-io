import { memo, useId, useRef, useState } from 'react';
import {
  Calendar,
  ChevronLeft,
  ChevronRight,
  Close,
  FolderOpen,
  HardDrive,
  Lock,
  Pencil,
  Plus,
  Search,
  Shelf,
  Upload,
} from '../icons/Icon';
import { CalendarView, TodayEntry } from '../../lib/calendar';
import { Dialog } from '../Dialog/Dialog';
import { useRailActions } from './RailActions';
import styles from './SpaceRail.module.css';

/** Full URL of the co-hosted cloud drive. When set, a "Cloud drive" link
 *  appears in the rail; the shared SSO cookie keeps the session across the jump.
 *  Empty (the default) hides it, so the editor still works standalone. */
const DRIVE_URL = (import.meta.env.VITE_DRIVE_URL as string | undefined) ?? '';

interface Props {
  calendar: CalendarView;
  entries: TodayEntry[];
  /** Label for the section under the calendar — "Today", or a date like "27 May". */
  entriesLabel: string;
  /** When set, the calendar cell for this day is highlighted and the entries
   *  are for that day (not today). Click another day to switch; click the
   *  same day or the clear button to reset to today. */
  selectedDay?: number | null;
  onClearSelectedDay?: () => void;
  onPickDate?: (value: string) => void;
  onNewEntry: () => void;
  onSelectFile: (path: string) => void;
  onSelectDay?: (day: number) => void;
  onOpenVault: () => void;
  onOpenPasskey?: () => void;
  hasPasskey?: boolean;
  activeSurface: 'reader' | 'vault' | 'new';
}

const WEEKDAYS = [
  ['S', 'Sunday'],
  ['M', 'Monday'],
  ['T', 'Tuesday'],
  ['W', 'Wednesday'],
  ['T', 'Thursday'],
  ['F', 'Friday'],
  ['S', 'Saturday'],
] as const;

function SpaceRailImpl({
  calendar,
  entries,
  entriesLabel,
  selectedDay = null,
  onClearSelectedDay,
  onPickDate,
  onNewEntry,
  onSelectFile,
  onSelectDay,
  onOpenVault,
  onOpenPasskey,
  hasPasskey,
  activeSurface,
}: Props) {
  const { onOpenSearch, onOpenUpload, onShiftMonth, onLock } = useRailActions();
  const [sheetOpen, setSheetOpen] = useState(false);
  const dateInputRef = useRef<HTMLInputElement | null>(null);
  const uid = useId();

  const days = Array.from({ length: calendar.daysInMonth }, (_, i) => i + 1);
  const activeDay = selectedDay ?? (calendar.today || 1);
  const pad = (value: number) => String(value).padStart(2, '0');
  const dateValue = `${calendar.year}-${pad(calendar.month + 1)}-${pad(activeDay)}`;
  const monthName = calendar.monthLabel.split(' ')[0];

  const openDatePicker = () => {
    const input = dateInputRef.current;
    if (!input) return;
    try {
      input.showPicker();
    } catch {
      // showPicker is missing or blocked: fall back to focusing the field.
      input.focus();
    }
  };

  // Shared by the desktop rail and the phone calendar sheet; `where` keeps ids unique.
  const calendarBlock = (where: string) => (
    <section className={styles.calSection} aria-labelledby={`${uid}-${where}-month`}>
      <div className={styles.calHeader}>
        <h2 id={`${uid}-${where}-month`} className={styles.calMonth}>
          {calendar.monthLabel}
        </h2>
        {onShiftMonth && (
          <>
            <button type="button" className={styles.iconBtn} onClick={() => onShiftMonth(-1)} aria-label="Previous month">
              <ChevronLeft size={16} />
            </button>
            <button type="button" className={styles.iconBtn} onClick={() => onShiftMonth(1)} aria-label="Next month">
              <ChevronRight size={16} />
            </button>
          </>
        )}
        {onPickDate && where === 'rail' && (
          <>
            <button type="button" className={styles.iconBtn} onClick={openDatePicker} aria-label="Jump to a date">
              <Calendar size={16} />
            </button>
            <input
              ref={dateInputRef}
              type="date"
              className={styles.dateInput}
              value={dateValue}
              tabIndex={-1}
              aria-label="Jump to a date"
              onChange={(event) => {
                if (event.target.value) {
                  onPickDate(event.target.value);
                }
              }}
            />
          </>
        )}
      </div>
      <div className={styles.calendar}>
        {WEEKDAYS.map(([letter, name], i) => (
          <abbr key={`h${i}`} className={styles.calHead} title={name}>
            {letter}
          </abbr>
        ))}
        {Array.from({ length: calendar.startWeekday }, (_, i) => (
          <span key={`e${i}`} aria-hidden />
        ))}
        {days.map((day) => {
          const hasNotes = calendar.filled.has(day);
          const isToday = day === calendar.today;
          const isSelected = day === selectedDay;
          const isClickable = !!onSelectDay;
          const className = [
            styles.calCell,
            isToday ? styles.calCellToday : '',
            isSelected ? styles.calCellSelected : '',
            hasNotes ? styles.calCellHas : '',
          ]
            .filter(Boolean)
            .join(' ');
          return (
            <button
              key={day}
              type="button"
              className={className}
              onClick={
                isClickable
                  ? () => {
                      onSelectDay?.(day);
                      setSheetOpen(false);
                    }
                  : undefined
              }
              disabled={!isClickable}
              aria-current={isToday ? 'date' : undefined}
              aria-pressed={isClickable ? isSelected : undefined}
              aria-label={`${day} ${monthName}${isToday ? ', today' : ''}${hasNotes ? ', has notes' : ', no notes'}`}
            >
              {day}
            </button>
          );
        })}
      </div>
    </section>
  );

  const entriesBlock = (where: string) => (
    <section className={styles.todaySection} aria-labelledby={`${uid}-${where}-entries`}>
      <div className={styles.todayHead}>
        <h2 id={`${uid}-${where}-entries`} className={styles.todayLabel}>
          {entriesLabel}
        </h2>
        {selectedDay != null && onClearSelectedDay && (
          <button type="button" className={styles.todayClear} onClick={onClearSelectedDay}>
            <Close size={12} aria-hidden /> Today
          </button>
        )}
        <span className={styles.todayCount}>
          {entries.length === 0 ? 'nothing yet' : `${entries.length} note${entries.length === 1 ? '' : 's'}`}
        </span>
      </div>
      {entries.length === 0 ? (
        <p className={styles.todayEmpty}>
          {selectedDay != null ? (
            <>No notes from that day.</>
          ) : (
            <>
              Begin where you are. Press <em>New entry</em>.
            </>
          )}
        </p>
      ) : (
        <ul className={styles.todayList}>
          {entries.map((entry) => (
            <li key={entry.path}>
              <button
                type="button"
                className={`${styles.todayBtn} ${entry.current ? styles.todayBtnCurrent : ''}`}
                aria-current={entry.current ? 'page' : undefined}
                onClick={() => {
                  onSelectFile(entry.path);
                  setSheetOpen(false);
                }}
              >
                <span className={styles.todayTime}>{entry.time}</span>
                <span className={styles.todayTitle}>{entry.title}</span>
              </button>
            </li>
          ))}
        </ul>
      )}
    </section>
  );

  return (
    <>
      <nav className={styles.rail} aria-label="SpaceIO">
        <div className={styles.brandRow}>
          <span className={styles.brandMark} aria-hidden>
            S
          </span>
          <span className={styles.brandName}>SpaceIO</span>
        </div>

        <button type="button" className={styles.newEntry} onClick={onNewEntry}>
          <Pencil size={16} aria-hidden /> New entry
        </button>

        <ul className={styles.navList}>
          <li>
            <button
              type="button"
              className={styles.navItem}
              onClick={onOpenVault}
              aria-current={activeSurface === 'vault' ? 'page' : undefined}
            >
              <Shelf size={18} aria-hidden /> Shelf
            </button>
          </li>
          {onOpenSearch && (
            <li>
              <button type="button" className={styles.navItem} onClick={onOpenSearch}>
                <Search size={18} aria-hidden /> Search
                <kbd className={styles.kbd} aria-hidden>
                  ⌘K
                </kbd>
              </button>
            </li>
          )}
          {onOpenUpload && (
            <li>
              <button type="button" className={styles.navItem} onClick={onOpenUpload}>
                <Upload size={18} aria-hidden /> Upload
              </button>
            </li>
          )}
          {DRIVE_URL && (
            <li>
              <a className={styles.navItem} href={DRIVE_URL}>
                <HardDrive size={18} aria-hidden /> Cloud drive
              </a>
            </li>
          )}
        </ul>

        {calendarBlock('rail')}
        {entriesBlock('rail')}

        <div className={styles.footer}>
          {onOpenPasskey && (
            <button type="button" className={styles.passkeyLink} onClick={onOpenPasskey}>
              <span className={`${styles.passkeyDot} ${hasPasskey ? styles.passkeyDotOn : ''}`} aria-hidden />
              {hasPasskey ? 'Passkey active' : 'Set up a passkey'}
            </button>
          )}
          <p className={styles.storage}>
            <HardDrive size={14} aria-hidden /> Self-hosted · encrypted at rest
          </p>
        </div>
      </nav>

      {/* Phones: the rail collapses into this bar; the calendar opens in a sheet. */}
      <nav className={styles.mobileBar} aria-label="SpaceIO">
        <button type="button" className={styles.mobileItem} onClick={() => setSheetOpen(true)} aria-haspopup="dialog">
          <Calendar size={22} aria-hidden />
          <span>Calendar</span>
        </button>
        <button
          type="button"
          className={styles.mobileItem}
          onClick={onOpenVault}
          aria-current={activeSurface === 'vault' ? 'page' : undefined}
        >
          <FolderOpen size={22} aria-hidden />
          <span>Shelf</span>
        </button>
        <button type="button" className={styles.mobileNew} onClick={onNewEntry} aria-label="New entry">
          <Plus size={24} aria-hidden />
        </button>
        {onOpenSearch && (
          <button type="button" className={styles.mobileItem} onClick={onOpenSearch}>
            <Search size={22} aria-hidden />
            <span>Search</span>
          </button>
        )}
        {onLock && (
          <button type="button" className={styles.mobileItem} onClick={onLock}>
            <Lock size={22} aria-hidden />
            <span>Lock</span>
          </button>
        )}
      </nav>

      {sheetOpen && (
        <Dialog onClose={() => setSheetOpen(false)} label="Calendar" panelClassName={styles.sheet} scrimClassName={styles.sheetScrim}>
          <div className={styles.sheetHandle} aria-hidden />
          {calendarBlock('sheet')}
          {entriesBlock('sheet')}
        </Dialog>
      )}
    </>
  );
}

/** Memoized so the rail doesn't re-render on every keystroke in the Reader;
 *  callers must keep callback props referentially stable for the memo to hit. */
export const SpaceRail = memo(SpaceRailImpl);
