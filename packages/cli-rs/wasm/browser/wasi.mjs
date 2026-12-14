// WASI preview 1 over an in-memory file system, for running astryx.wasm
// where no operating system gives it files: a browser, or a test.
//
// The file system holds directories, regular files and symbolic links,
// with sizes, inode numbers and times, and takes writes. Paths resolve as
// POSIX resolves them: `..` steps back along the path walked, and symbolic
// links are followed (at most 40 in one lookup). One directory, `/`, is
// preopened. Standard input is empty; standard output and standard error
// go to callbacks. The imports cover the calls the CLI makes (see
// `wasiImports`); the `astryx_host` imports offer nothing, as
// `../host-none.wat` does.

const ERRNO = {
  SUCCESS: 0,
  BADF: 8,
  EXIST: 20,
  INVAL: 28,
  ISDIR: 31,
  LOOP: 32,
  NOENT: 44,
  NOSYS: 52,
  NOTDIR: 54,
  NOTEMPTY: 55,
  NOTSUP: 58,
  PERM: 63,
};

const FILETYPE = {UNKNOWN: 0, DIRECTORY: 3, REGULAR_FILE: 4, SYMBOLIC_LINK: 7};
const LOOKUP_SYMLINK_FOLLOW = 1;
const OFLAGS = {CREAT: 1, DIRECTORY: 2, EXCL: 4, TRUNC: 8};
const FDFLAGS_APPEND = 1;
const FSTFLAGS = {ATIM: 1, ATIM_NOW: 2, MTIM: 4, MTIM_NOW: 8};
const ALL_RIGHTS = 0x1fffffffn;
const MAX_SYMLINKS = 40;
const PREOPEN_FD = 3;

/** Thrown by `proc_exit` to unwind the module with its exit code. */
export class Exit extends Error {
  constructor(code) {
    super(`exit ${code}`);
    this.code = code;
  }
}

class FsError extends Error {
  constructor(errno) {
    super(`errno ${errno}`);
    this.errno = errno;
  }
}

const fail = errno => {
  throw new FsError(errno);
};

let nextIno = 1n;

/** A directory, regular file or symbolic link. Times are in nanoseconds. */
class Node {
  constructor(kind, mtime) {
    this.kind = kind;
    this.ino = nextIno++;
    this.atime = this.mtime = this.ctime = mtime;
  }
  get filetype() {
    return {
      dir: FILETYPE.DIRECTORY,
      file: FILETYPE.REGULAR_FILE,
      link: FILETYPE.SYMBOLIC_LINK,
    }[this.kind];
  }
  get size() {
    if (this.kind === 'file') return BigInt(this.data.length);
    if (this.kind === 'link')
      return BigInt(new TextEncoder().encode(this.target).length);
    return 4096n;
  }
}

export const dir = (mtime = 0n) =>
  Object.assign(new Node('dir', mtime), {entries: new Map()});
export const file = (data, mtime = 0n) =>
  Object.assign(new Node('file', mtime), {data});
export const symlink = (target, mtime = 0n) =>
  Object.assign(new Node('link', mtime), {target});

/** The time now, in nanoseconds since the epoch. */
const now = () => BigInt(Date.now()) * 1000000n;

/**
 * Finds `path` from directory `start`. `stack` is the chain of directories
 * from the root to `start`, so `..` can step back. Returns
 * `{parent, name, node, stack}`: the directory that holds the last
 * component, its name, the node (undefined when it does not exist), and
 * the chain of directories from the root to the node, the node excluded.
 * With `follow`, a symbolic link in the last component is followed too.
 */
function lookup(root, stack, path, follow, depth = {links: 0}) {
  if (path === '') fail(ERRNO.NOENT);
  let chain = path.startsWith('/') ? [root] : stack.slice();
  const parts = path.split('/');
  // A trailing slash names a directory: follow a link in the last component.
  const trailingSlash = parts.length > 1 && parts[parts.length - 1] === '';
  const names = parts.filter(p => p !== '' && p !== '.');
  const here = name => {
    const node = chain[chain.length - 1];
    return {
      parent: chain[chain.length - 2] ?? node,
      name,
      node,
      stack: chain.slice(0, -1),
    };
  };
  if (names.length === 0) return here('.');
  for (let i = 0; i < names.length; i++) {
    const name = names[i];
    const last = i === names.length - 1;
    const current = chain[chain.length - 1];
    if (current.kind !== 'dir') fail(ERRNO.NOTDIR);
    if (name === '..') {
      if (chain.length > 1) chain = chain.slice(0, -1);
      if (last) return here('..');
      continue;
    }
    const node = current.entries.get(name);
    if (last && !(follow || trailingSlash))
      return {parent: current, name, node, stack: chain};
    if (node === undefined) {
      if (last) return {parent: current, name, node, stack: chain};
      fail(ERRNO.NOENT);
    }
    if (node.kind === 'link') {
      if (++depth.links > MAX_SYMLINKS) fail(ERRNO.LOOP);
      const target = lookup(root, chain, node.target, true, depth);
      if (target.node === undefined) {
        if (last) return target;
        fail(ERRNO.NOENT);
      }
      if (last) return target;
      chain = [...target.stack, target.node];
      continue;
    }
    if (last) return {parent: current, name, node, stack: chain};
    chain = chain.concat(node);
  }
  throw new Error('unreachable');
}

/**
 * The WASI preview 1 imports for one run of a module.
 *
 * `root` is the file system (a `dir()`), shared across runs, so a run sees
 * what earlier runs wrote. `args` and `env` (an object) go to the module.
 * `stdout` and `stderr` receive each write as a Uint8Array.
 * Call `bind(memory)` with the instance's memory before `_start`.
 */
export function wasiImports({root, args, env, stdout, stderr}) {
  let memory;
  const view = () => new DataView(memory.buffer);
  const bytes = () => new Uint8Array(memory.buffer);
  const encoder = new TextEncoder();
  const decoder = new TextDecoder();
  const str = (ptr, len) => decoder.decode(bytes().subarray(ptr, ptr + len));

  const argBytes = args.map(a => encoder.encode(`${a}\0`));
  const envBytes = Object.entries(env).map(([k, v]) =>
    encoder.encode(`${k}=${v}\0`),
  );

  const fds = new Map();
  fds.set(0, {kind: 'stdin'});
  fds.set(1, {kind: 'out', sink: stdout});
  fds.set(2, {kind: 'out', sink: stderr});
  fds.set(PREOPEN_FD, {kind: 'dir', node: root, stack: [], preopen: '/'});

  const allocFd = () => {
    let fd = PREOPEN_FD + 1;
    while (fds.has(fd)) fd++;
    return fd;
  };

  const dirFd = fd => {
    const entry = fds.get(fd);
    if (!entry) fail(ERRNO.BADF);
    if (entry.kind !== 'dir') fail(ERRNO.NOTDIR);
    return entry;
  };

  /** Resolves a path relative to directory descriptor `fd`. */
  const resolve = (fd, ptr, len, follow) => {
    const entry = dirFd(fd);
    return lookup(root, [...entry.stack, entry.node], str(ptr, len), follow);
  };

  const writeFilestat = (ptr, node) => {
    const v = view();
    v.setBigUint64(ptr, 1n, true);
    v.setBigUint64(ptr + 8, node.ino, true);
    v.setUint8(ptr + 16, node.filetype);
    v.setBigUint64(ptr + 24, 1n, true);
    v.setBigUint64(ptr + 32, node.size, true);
    v.setBigUint64(ptr + 40, node.atime, true);
    v.setBigUint64(ptr + 48, node.mtime, true);
    v.setBigUint64(ptr + 56, node.ctime, true);
  };

  const writeList = (list, ptrsPtr, bufPtr) => {
    const v = view();
    const b = bytes();
    for (const item of list) {
      v.setUint32(ptrsPtr, bufPtr, true);
      b.set(item, bufPtr);
      ptrsPtr += 4;
      bufPtr += item.length;
    }
    return ERRNO.SUCCESS;
  };

  const writeSizes = (list, countPtr, sizePtr) => {
    const v = view();
    v.setUint32(countPtr, list.length, true);
    v.setUint32(
      sizePtr,
      list.reduce((n, item) => n + item.length, 0),
      true,
    );
    return ERRNO.SUCCESS;
  };

  /** Reads the iovec array at `ptr` as [address, length] pairs. */
  const iovecs = (ptr, count) => {
    const v = view();
    const list = [];
    for (let i = 0; i < count; i++)
      list.push([
        v.getUint32(ptr + i * 8, true),
        v.getUint32(ptr + i * 8 + 4, true),
      ]);
    return list;
  };

  const touch = node => {
    node.mtime = node.ctime = now();
  };

  const link = (parent, name, node) => {
    if (parent.entries.has(name)) fail(ERRNO.EXIST);
    parent.entries.set(name, node);
    touch(parent);
  };

  const calls = {
    args_get: (argvPtr, bufPtr) => writeList(argBytes, argvPtr, bufPtr),
    args_sizes_get: (countPtr, sizePtr) =>
      writeSizes(argBytes, countPtr, sizePtr),
    environ_get: (envPtr, bufPtr) => writeList(envBytes, envPtr, bufPtr),
    environ_sizes_get: (countPtr, sizePtr) =>
      writeSizes(envBytes, countPtr, sizePtr),

    clock_time_get(id, _precision, ptr) {
      const t = id === 0 ? now() : BigInt(Math.round(performance.now() * 1e6));
      view().setBigUint64(ptr, t, true);
      return ERRNO.SUCCESS;
    },

    random_get(ptr, len) {
      const b = bytes();
      for (let i = 0; i < len; i += 65536)
        crypto.getRandomValues(
          b.subarray(ptr + i, ptr + Math.min(len, i + 65536)),
        );
      return ERRNO.SUCCESS;
    },

    sched_yield: () => ERRNO.SUCCESS,

    poll_oneoff(inPtr, outPtr, count, neventsPtr) {
      // Clock subscriptions only: the CLI sleeps, it never waits on a
      // descriptor. A worker may block, so the wait spins to the deadline.
      const v = view();
      let deadline = 0;
      for (let i = 0; i < count; i++) {
        const sub = inPtr + i * 48;
        if (v.getUint8(sub + 8) !== 0) return ERRNO.NOTSUP;
        const timeout = Number(v.getBigUint64(sub + 24, true)) / 1e6;
        const absolute = (v.getUint16(sub + 40, true) & 1) !== 0;
        const clockNow =
          v.getUint32(sub + 16, true) === 0 ? Date.now() : performance.now();
        deadline = Math.max(
          deadline,
          performance.now() + (absolute ? timeout - clockNow : timeout),
        );
      }
      while (performance.now() < deadline);
      for (let i = 0; i < count; i++) {
        const event = outPtr + i * 32;
        v.setBigUint64(event, v.getBigUint64(inPtr + i * 48, true), true);
        v.setUint16(event + 8, ERRNO.SUCCESS, true);
        v.setUint8(event + 10, 0);
      }
      v.setUint32(neventsPtr, count, true);
      return ERRNO.SUCCESS;
    },

    proc_exit(code) {
      throw new Exit(code);
    },

    fd_prestat_get(fd, ptr) {
      const entry = fds.get(fd);
      if (!entry) return ERRNO.BADF;
      if (!entry.preopen) return ERRNO.BADF;
      const v = view();
      v.setUint8(ptr, 0);
      v.setUint32(ptr + 4, encoder.encode(entry.preopen).length, true);
      return ERRNO.SUCCESS;
    },

    fd_prestat_dir_name(fd, ptr, len) {
      const entry = fds.get(fd);
      if (!entry?.preopen) return ERRNO.BADF;
      bytes().set(encoder.encode(entry.preopen).subarray(0, len), ptr);
      return ERRNO.SUCCESS;
    },

    fd_fdstat_get(fd, ptr) {
      const entry = fds.get(fd);
      if (!entry) return ERRNO.BADF;
      // Standard streams are files here, as when a shell redirects them:
      // no terminal.
      const type =
        entry.kind === 'dir' ? FILETYPE.DIRECTORY : FILETYPE.REGULAR_FILE;
      const v = view();
      v.setUint8(ptr, type);
      v.setUint16(ptr + 2, entry.append ? FDFLAGS_APPEND : 0, true);
      v.setBigUint64(ptr + 8, ALL_RIGHTS, true);
      v.setBigUint64(ptr + 16, ALL_RIGHTS, true);
      return ERRNO.SUCCESS;
    },

    fd_filestat_get(fd, ptr) {
      const entry = fds.get(fd);
      if (!entry) return ERRNO.BADF;
      if (entry.node) {
        writeFilestat(ptr, entry.node);
      } else {
        bytes().fill(0, ptr, ptr + 64);
        view().setUint8(ptr + 16, FILETYPE.REGULAR_FILE);
      }
      return ERRNO.SUCCESS;
    },

    fd_filestat_set_times(fd, atim, mtim, flags) {
      const entry = fds.get(fd);
      if (!entry) return ERRNO.BADF;
      if (!entry.node) return ERRNO.SUCCESS;
      const t = now();
      if (flags & FSTFLAGS.ATIM) entry.node.atime = atim;
      if (flags & FSTFLAGS.ATIM_NOW) entry.node.atime = t;
      if (flags & FSTFLAGS.MTIM) entry.node.mtime = mtim;
      if (flags & FSTFLAGS.MTIM_NOW) entry.node.mtime = t;
      entry.node.ctime = t;
      return ERRNO.SUCCESS;
    },

    fd_close(fd) {
      if (!fds.has(fd)) return ERRNO.BADF;
      fds.delete(fd);
      return ERRNO.SUCCESS;
    },

    fd_read(fd, iovsPtr, iovsLen, nreadPtr) {
      const entry = fds.get(fd);
      if (!entry) return ERRNO.BADF;
      if (entry.kind === 'dir') return ERRNO.ISDIR;
      let total = 0;
      if (entry.kind === 'file') {
        const data = entry.node.data;
        const b = bytes();
        for (const [ptr, len] of iovecs(iovsPtr, iovsLen)) {
          const chunk = data.subarray(entry.pos, entry.pos + len);
          b.set(chunk, ptr);
          entry.pos += chunk.length;
          total += chunk.length;
          if (chunk.length < len) break;
        }
      }
      view().setUint32(nreadPtr, total, true);
      return ERRNO.SUCCESS;
    },

    fd_write(fd, iovsPtr, iovsLen, nwrittenPtr) {
      const entry = fds.get(fd);
      if (!entry) return ERRNO.BADF;
      if (entry.kind === 'dir') return ERRNO.ISDIR;
      if (entry.kind === 'stdin') return ERRNO.BADF;
      const b = bytes();
      let total = 0;
      for (const [ptr, len] of iovecs(iovsPtr, iovsLen)) {
        const chunk = b.slice(ptr, ptr + len);
        if (entry.kind === 'out') {
          entry.sink(chunk);
        } else {
          const node = entry.node;
          if (entry.append) entry.pos = node.data.length;
          const end = entry.pos + chunk.length;
          if (end > node.data.length) {
            const grown = new Uint8Array(end);
            grown.set(node.data);
            node.data = grown;
          }
          node.data.set(chunk, entry.pos);
          entry.pos = end;
          touch(node);
        }
        total += len;
      }
      view().setUint32(nwrittenPtr, total, true);
      return ERRNO.SUCCESS;
    },

    fd_readdir(fd, bufPtr, bufLen, cookie, usedPtr) {
      const entry = dirFd(fd);
      const node = entry.node;
      const parent = entry.stack[entry.stack.length - 1] ?? node;
      const list = [['.', node], ['..', parent], ...node.entries];
      const out = new Uint8Array(bufLen);
      let used = 0;
      for (let i = Number(cookie); i < list.length && used < bufLen; i++) {
        const [name, child] = list[i];
        const nameBytes = encoder.encode(name);
        const record = new Uint8Array(24 + nameBytes.length);
        const rv = new DataView(record.buffer);
        rv.setBigUint64(0, BigInt(i + 1), true);
        rv.setBigUint64(8, child.ino, true);
        rv.setUint32(16, nameBytes.length, true);
        rv.setUint8(20, child.filetype);
        record.set(nameBytes, 24);
        // A record that does not fit is cut at the end of the buffer: the
        // caller sees a full buffer and asks again with a larger one.
        const n = Math.min(record.length, bufLen - used);
        out.set(record.subarray(0, n), used);
        used += n;
      }
      bytes().set(out.subarray(0, used), bufPtr);
      view().setUint32(usedPtr, used, true);
      return ERRNO.SUCCESS;
    },

    path_open(
      fd,
      dirflags,
      pathPtr,
      pathLen,
      oflags,
      _rightsBase,
      _rightsInheriting,
      fdflags,
      fdPtr,
    ) {
      const follow = (dirflags & LOOKUP_SYMLINK_FOLLOW) !== 0;
      let found = resolve(fd, pathPtr, pathLen, follow);
      let node = found.node;
      if (node && oflags & OFLAGS.CREAT && oflags & OFLAGS.EXCL)
        return ERRNO.EXIST;
      if (node?.kind === 'link') return ERRNO.LOOP;
      if (!node) {
        if (!(oflags & OFLAGS.CREAT)) return ERRNO.NOENT;
        if (oflags & OFLAGS.DIRECTORY) return ERRNO.INVAL;
        node = file(new Uint8Array(0), now());
        link(found.parent, found.name, node);
        found = {...found, node};
      }
      if (oflags & OFLAGS.DIRECTORY && node.kind !== 'dir') return ERRNO.NOTDIR;
      const newFd = allocFd();
      if (node.kind === 'dir') {
        if (oflags & (OFLAGS.CREAT | OFLAGS.TRUNC)) return ERRNO.ISDIR;
        fds.set(newFd, {kind: 'dir', node, stack: found.stack});
      } else {
        if (oflags & OFLAGS.TRUNC) {
          node.data = new Uint8Array(0);
          touch(node);
        }
        fds.set(newFd, {
          kind: 'file',
          node,
          pos: 0,
          append: (fdflags & FDFLAGS_APPEND) !== 0,
        });
      }
      view().setUint32(fdPtr, newFd, true);
      return ERRNO.SUCCESS;
    },

    path_filestat_get(fd, flags, pathPtr, pathLen, ptr) {
      const {node} = resolve(
        fd,
        pathPtr,
        pathLen,
        (flags & LOOKUP_SYMLINK_FOLLOW) !== 0,
      );
      if (!node) return ERRNO.NOENT;
      writeFilestat(ptr, node);
      return ERRNO.SUCCESS;
    },

    path_readlink(fd, pathPtr, pathLen, bufPtr, bufLen, usedPtr) {
      const {node} = resolve(fd, pathPtr, pathLen, false);
      if (!node) return ERRNO.NOENT;
      if (node.kind !== 'link') return ERRNO.INVAL;
      const target = encoder.encode(node.target).subarray(0, bufLen);
      bytes().set(target, bufPtr);
      view().setUint32(usedPtr, target.length, true);
      return ERRNO.SUCCESS;
    },

    path_create_directory(fd, pathPtr, pathLen) {
      const {parent, name, node} = resolve(fd, pathPtr, pathLen, false);
      if (node) return ERRNO.EXIST;
      link(parent, name, dir(now()));
      return ERRNO.SUCCESS;
    },

    path_remove_directory(fd, pathPtr, pathLen) {
      const {parent, name, node} = resolve(fd, pathPtr, pathLen, false);
      if (!node) return ERRNO.NOENT;
      if (node.kind !== 'dir') return ERRNO.NOTDIR;
      if (node.entries.size > 0) return ERRNO.NOTEMPTY;
      if (node === root) return ERRNO.PERM;
      parent.entries.delete(name);
      touch(parent);
      return ERRNO.SUCCESS;
    },

    path_unlink_file(fd, pathPtr, pathLen) {
      const {parent, name, node} = resolve(fd, pathPtr, pathLen, false);
      if (!node) return ERRNO.NOENT;
      if (node.kind === 'dir') return ERRNO.ISDIR;
      parent.entries.delete(name);
      touch(parent);
      return ERRNO.SUCCESS;
    },

    path_rename(oldFd, oldPtr, oldLen, newFd, newPtr, newLen) {
      const from = resolve(oldFd, oldPtr, oldLen, false);
      const to = resolve(newFd, newPtr, newLen, false);
      if (!from.node) return ERRNO.NOENT;
      if (to.node === from.node) return ERRNO.SUCCESS;
      if (to.node) {
        if (from.node.kind === 'dir') {
          if (to.node.kind !== 'dir') return ERRNO.NOTDIR;
          if (to.node.entries.size > 0) return ERRNO.NOTEMPTY;
        } else if (to.node.kind === 'dir') {
          return ERRNO.ISDIR;
        }
      }
      from.parent.entries.delete(from.name);
      to.parent.entries.set(to.name, from.node);
      touch(from.parent);
      touch(to.parent);
      return ERRNO.SUCCESS;
    },

    path_link(oldFd, oldFlags, oldPtr, oldLen, newFd, newPtr, newLen) {
      const from = resolve(
        oldFd,
        oldPtr,
        oldLen,
        (oldFlags & LOOKUP_SYMLINK_FOLLOW) !== 0,
      );
      if (!from.node) return ERRNO.NOENT;
      if (from.node.kind === 'dir') return ERRNO.PERM;
      const to = resolve(newFd, newPtr, newLen, false);
      if (to.node) return ERRNO.EXIST;
      link(to.parent, to.name, from.node);
      return ERRNO.SUCCESS;
    },

    path_symlink(targetPtr, targetLen, fd, pathPtr, pathLen) {
      const target = str(targetPtr, targetLen);
      const {parent, name, node} = resolve(fd, pathPtr, pathLen, false);
      if (node) return ERRNO.EXIST;
      link(parent, name, symlink(target, now()));
      return ERRNO.SUCCESS;
    },
  };

  const wasi = {};
  for (const [name, fn] of Object.entries(calls)) {
    wasi[name] = (...a) => {
      try {
        return fn(...a);
      } catch (error) {
        if (error instanceof FsError) return error.errno;
        throw error;
      }
    };
  }
  const notImplemented = () => ERRNO.NOSYS;
  return {
    imports: {
      wasi_snapshot_preview1: new Proxy(wasi, {
        get: (t, k) => t[k] ?? notImplemented,
      }),
      astryx_host: {request: () => -1, take: () => {}},
    },
    bind(instanceMemory) {
      memory = instanceMemory;
    },
  };
}

/** The exit code of a Rust panic in a native build; in WebAssembly a panic traps. */
export const PANIC_EXIT = 101;

/**
 * Runs `module` (a WebAssembly.Module) once to its end. Returns
 * `{code, stdout, stderr}` with the output as Uint8Arrays.
 */
export async function run(module, {root, args, env}) {
  const out = [];
  const err = [];
  const wasi = wasiImports({
    root,
    args,
    env,
    stdout: c => out.push(c),
    stderr: c => err.push(c),
  });
  const instance = await WebAssembly.instantiate(module, wasi.imports);
  wasi.bind(instance.exports.memory);
  let code = 0;
  try {
    instance.exports._start();
  } catch (error) {
    if (error instanceof Exit) code = error.code;
    else if (error instanceof WebAssembly.RuntimeError) code = PANIC_EXIT;
    else throw error;
  }
  return {code, stdout: concat(out), stderr: concat(err)};
}

function concat(chunks) {
  const all = new Uint8Array(chunks.reduce((n, c) => n + c.length, 0));
  let at = 0;
  for (const c of chunks) {
    all.set(c, at);
    at += c.length;
  }
  return all;
}

// The pack: a file tree in one buffer, gzip-compressed by `pack.mjs`.
// Layout: "AXFS1\n", a 4-byte little-endian length, a JSON header
// `{meta, entries}`, then the bytes of every file in entry order. `meta` is
// free-form (the pack script records the module's path there); each entry
// is `[path, type, mtimeNs, size | linkTarget]` in tree order, with type
// "d", "f" or "l".
const MAGIC = 'AXFS1\n';

/** Builds a pack (uncompressed) from entries `{path, type, mtime, data, target}`. */
export function encodePack(entries, meta) {
  const index = entries.map(e => [
    e.path,
    e.type,
    String(e.mtime),
    e.type === 'f' ? e.data.length : e.type === 'l' ? e.target : 0,
  ]);
  const head = new TextEncoder().encode(JSON.stringify({meta, entries: index}));
  const files = entries.filter(e => e.type === 'f').map(e => e.data);
  const magic = new TextEncoder().encode(MAGIC);
  const out = new Uint8Array(
    magic.length + 4 + head.length + files.reduce((n, d) => n + d.length, 0),
  );
  out.set(magic, 0);
  new DataView(out.buffer).setUint32(magic.length, head.length, true);
  out.set(head, magic.length + 4);
  let at = magic.length + 4 + head.length;
  for (const d of files) {
    out.set(d, at);
    at += d.length;
  }
  return out;
}

/** Reads a pack (uncompressed) into a file tree; returns `{root, meta}`. */
export function decodePack(buf) {
  const magic = new TextDecoder().decode(buf.subarray(0, MAGIC.length));
  if (magic !== MAGIC) throw new Error('not a file pack');
  const headLen = new DataView(buf.buffer, buf.byteOffset).getUint32(
    MAGIC.length,
    true,
  );
  let at = MAGIC.length + 4;
  const {meta, entries: index} = JSON.parse(
    new TextDecoder().decode(buf.subarray(at, at + headLen)),
  );
  at += headLen;
  const root = dir();
  for (const [path, type, mtimeText, extra] of index) {
    const mtime = BigInt(mtimeText);
    const names = path.split('/').filter(Boolean);
    let here = root;
    for (const name of names.slice(0, -1)) {
      let next = here.entries.get(name);
      if (!next) here.entries.set(name, (next = dir(mtime)));
      here = next;
    }
    const name = names[names.length - 1];
    if (name === undefined) {
      root.atime = root.mtime = root.ctime = mtime;
      continue;
    }
    if (type === 'd') {
      const existing = here.entries.get(name);
      if (existing) existing.atime = existing.mtime = existing.ctime = mtime;
      else here.entries.set(name, dir(mtime));
    } else if (type === 'f') {
      here.entries.set(name, file(buf.subarray(at, at + extra), mtime));
      at += extra;
    } else {
      here.entries.set(name, symlink(extra, mtime));
    }
  }
  return {root, meta};
}

/** Finds the regular file at absolute `path` in a tree, following links. */
export function readFile(root, path) {
  const {node} = lookup(root, [], path, true);
  if (node?.kind !== 'file') throw new Error(`no file at ${path}`);
  return node.data;
}
