// A leading line comment.
import * as React from 'react';
import {Fragment, useState} from 'react';
import type {ReactNode} from 'react';
import {type IconProps, Star} from './star';
import Unused from './unused';

/** Props of the badge. */
interface BadgeProps {
  label: string;
  count?: number;
}

type Size = 'sm' | 'md';

const sizes: Record<Size, number> = {sm: 12, md: 16};

export function Badge({label, count = 0}: BadgeProps): ReactNode {
  const [open, setOpen] = useState<boolean>(false);
  // Toggle on click.
  return (
    <span className="badge" data-count={count} onClick={() => setOpen(!open)}>
      {label}
      {count > 0 && <b>{count}</b>}
      <>
        <i key="a" />
        text   with   spaces
        {' '}
      </>
    </span>
  );
}

export const icons = {
  star: <Star size={sizes.md} {...({} as IconProps)} />,
  list: [1, 2].map(n => <li key={n}>{n}</li>),
  frag: <Fragment><em>x</em></Fragment>,
  entity: <p title="a &amp; b">&copy; 2024 &lt;tag&gt;</p>,
  member: <React.Fragment>ok</React.Fragment>,
  lower: <div aria-label='single' hidden />,
};

export default Badge;
