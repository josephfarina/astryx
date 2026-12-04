import React from 'react';
const Comp = <T,>(props: {value: T}) => <div>{String(props.value)}</div>;
export const tree = (
  <div>
    {/* a comment child */}
    <Comp<number> value={1} />
    {cond ? <a href="#">yes</a> : null}
    <svg viewBox="0 0 24 24"><path d="M0 0h24v24H0z" fill="none" /></svg>
  </div>
);
export const many = <ul>{items.map((item, index) => <li key={item.id ?? index} {...item}>{item.label}</li>)}</ul>;
export const keyed = <div {...props} key="after-spread" />;
export const nested = { a: { b: { c: [1, { d: 2 }] } }, e: [], f: {} };
export const arrow = async (a: number, ...rest: string[]): Promise<void> => { await a; };
export const longCall = someFunction(argumentNumberOne, argumentNumberTwo, argumentNumberThree, argumentNumberFour);
export const cond = a ? b : c ? d : e;
export const seq = (a, b);
export const assign = (x = 1);
export const iife = (function () { return 1; })();
export const objArrow = () => ({ a: 1 });
export const tagged = tag`hello ${world}`;
