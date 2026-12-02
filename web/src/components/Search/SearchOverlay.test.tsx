import { describe, expect, it, vi } from 'vitest';
import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';

vi.mock('../../api/client', () => ({
  api: {
    search: vi.fn(async () => ({
      hits: [
        { path: 'Photographs/tram.png', title: null, snippet: 'Lisbon tram' },
        { path: 'Journal/lisbon.md', title: 'Lisbon, day three', snippet: 'We walked up to the castle' },
        { path: 'Journal/day-one.md', title: 'Lisbon, day one', snippet: 'Landed late' },
      ],
    })),
  },
}));

import { SearchOverlay } from './SearchOverlay';

describe('SearchOverlay', () => {
  it('is a labelled combobox whose active option follows the arrow keys, notes first', async () => {
    const user = userEvent.setup();
    const onSelect = vi.fn();
    render(<SearchOverlay open onClose={vi.fn()} onSelect={onSelect} />);

    const combo = screen.getByRole('combobox', { name: 'Search notes, documents and photos' });
    await waitFor(() => expect(combo).toHaveFocus());
    await user.type(combo, 'lisbon');

    const options = await screen.findAllByRole('option');
    // Grouped: the two notes, then the photo.
    expect(options.map((o) => o.querySelector('div')?.textContent)).toEqual([
      'Lisbon, day three',
      'Lisbon, day one',
      'tram.png',
    ]);
    expect(screen.getByRole('group', { name: 'Notes' })).toBeInTheDocument();
    expect(screen.getByRole('group', { name: 'Files' })).toBeInTheDocument();

    expect(combo).toHaveAttribute('aria-activedescendant', options[0].id);
    expect(options[0]).toHaveAttribute('aria-selected', 'true');
    await user.keyboard('{ArrowDown}');
    expect(combo).toHaveAttribute('aria-activedescendant', options[1].id);
    expect(options[1]).toHaveAttribute('aria-selected', 'true');

    await user.keyboard('{Enter}');
    expect(onSelect).toHaveBeenCalledWith('Journal/day-one.md');
  });

  it('has a visible Close button (phones have no Escape key)', async () => {
    const user = userEvent.setup();
    const onClose = vi.fn();
    render(<SearchOverlay open onClose={onClose} onSelect={vi.fn()} />);
    await user.click(screen.getByRole('button', { name: 'Close search' }));
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it('closes on Escape', async () => {
    const user = userEvent.setup();
    const onClose = vi.fn();
    render(<SearchOverlay open onClose={onClose} onSelect={vi.fn()} />);
    await waitFor(() => expect(screen.getByRole('combobox')).toHaveFocus());
    await user.keyboard('{Escape}');
    expect(onClose).toHaveBeenCalledTimes(1);
  });
});
