import { describe, expect, it, vi } from 'vitest';
import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { SpaceCard } from './SpaceCard';
import type { TreeFile } from '../../api/client';

const note: TreeFile = {
  type: 'file',
  name: 'lisbon.md',
  path: 'Journal/lisbon.md',
  kind: 'md',
  updated: '2026-11-28T10:00:00Z',
  size: 120,
};

describe('SpaceCard', () => {
  it('has a selection toggle named after the entry, always in the page', async () => {
    const user = userEvent.setup();
    const onToggleSelect = vi.fn();
    const onOpen = vi.fn();
    render(
      <SpaceCard
        file={note}
        excerpt={{ title: 'Lisbon, day three', excerpt: 'We walked up to the castle.' }}
        onOpen={onOpen}
        onToggleSelect={onToggleSelect}
      />,
    );
    const toggle = screen.getByRole('button', { name: 'Select Lisbon, day three' });
    expect(toggle).toHaveAttribute('aria-pressed', 'false');
    await user.click(toggle);
    expect(onToggleSelect).toHaveBeenCalledWith(note, { shift: false, cmd: false });
    expect(onOpen).not.toHaveBeenCalled();
  });

  it('reflects the selected state', () => {
    render(<SpaceCard file={note} selected onOpen={vi.fn()} onToggleSelect={vi.fn()} />);
    expect(screen.getByRole('button', { name: 'Select lisbon' })).toHaveAttribute('aria-pressed', 'true');
  });

  it('opens the actions menu from the ⋯ button, below the button', async () => {
    const user = userEvent.setup();
    const onContextMenu = vi.fn();
    render(<SpaceCard file={note} onOpen={vi.fn()} onContextMenu={onContextMenu} />);
    await user.click(screen.getByRole('button', { name: 'Actions for lisbon' }));
    expect(onContextMenu).toHaveBeenCalledTimes(1);
    expect(onContextMenu.mock.calls[0][0]).toBe(note);
  });
});
