import { useState } from 'react';
import { describe, expect, it, vi } from 'vitest';
import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { ContextMenu, MenuItem } from './ContextMenu';

function Harness({ items }: { items: MenuItem[] }) {
  const [open, setOpen] = useState(false);
  return (
    <>
      <button type="button" onClick={() => setOpen(true)}>
        Actions for Lisbon
      </button>
      <ContextMenu open={open} x={10} y={10} items={items} label="Actions for Lisbon" onClose={() => setOpen(false)} />
    </>
  );
}

const items = (onRename = vi.fn()): MenuItem[] => [
  { label: 'Open', onClick: vi.fn() },
  { label: 'Rename…', onClick: onRename },
  { label: 'Disabled', onClick: vi.fn(), disabled: true },
  { label: '', onClick: vi.fn(), divider: true },
  { label: 'Delete', onClick: vi.fn(), destructive: true },
];

describe('ContextMenu', () => {
  it('focuses the first item and moves with arrows, Home and End (skipping disabled items)', async () => {
    const user = userEvent.setup();
    render(<Harness items={items()} />);
    await user.click(screen.getByRole('button', { name: 'Actions for Lisbon' }));

    expect(screen.getByRole('menu', { name: 'Actions for Lisbon' })).toBeInTheDocument();
    expect(screen.getByRole('menuitem', { name: 'Open' })).toHaveFocus();
    await user.keyboard('{ArrowDown}');
    expect(screen.getByRole('menuitem', { name: 'Rename…' })).toHaveFocus();
    await user.keyboard('{ArrowDown}');
    expect(screen.getByRole('menuitem', { name: 'Delete' })).toHaveFocus();
    await user.keyboard('{ArrowDown}');
    expect(screen.getByRole('menuitem', { name: 'Open' })).toHaveFocus();
    await user.keyboard('{End}');
    expect(screen.getByRole('menuitem', { name: 'Delete' })).toHaveFocus();
    await user.keyboard('{Home}');
    expect(screen.getByRole('menuitem', { name: 'Open' })).toHaveFocus();
    await user.keyboard('{ArrowUp}');
    expect(screen.getByRole('menuitem', { name: 'Delete' })).toHaveFocus();
  });

  it('runs an item with Enter, closes, and returns focus to the opener', async () => {
    const user = userEvent.setup();
    const onRename = vi.fn();
    render(<Harness items={items(onRename)} />);
    const opener = screen.getByRole('button', { name: 'Actions for Lisbon' });
    await user.click(opener);
    await user.keyboard('{ArrowDown}{Enter}');
    expect(onRename).toHaveBeenCalledTimes(1);
    expect(screen.queryByRole('menu')).not.toBeInTheDocument();
    expect(opener).toHaveFocus();
  });

  it('closes on Escape', async () => {
    const user = userEvent.setup();
    render(<Harness items={items()} />);
    const opener = screen.getByRole('button', { name: 'Actions for Lisbon' });
    await user.click(opener);
    await user.keyboard('{Escape}');
    expect(screen.queryByRole('menu')).not.toBeInTheDocument();
    expect(opener).toHaveFocus();
  });
});
