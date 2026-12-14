// The Web Worker that runs the Astryx CLI for the demo page (runner.mjs).
// The module blocks the thread it runs on; in a worker the page stays
// responsive while a command runs.
//
// Messages in:  {type: 'load', pack}    the gzip-compressed file pack
//               {type: 'run', id, args} one command (argv after `astryx`)
// Messages out: {type: 'ready', unpackMs, compileMs, files}
//               {type: 'done', id, code, stdout, stderr, ms}
//               {type: 'error', id?, message}

import {createRunner} from './runner.mjs';

const runner = createRunner();

self.onmessage = async ({data}) => {
  try {
    if (data.type === 'load')
      self.postMessage({type: 'ready', ...(await runner.load(data.pack))});
    else if (data.type === 'run')
      self.postMessage({
        type: 'done',
        id: data.id,
        ...(await runner.run(data.args)),
      });
  } catch (error) {
    self.postMessage({
      type: 'error',
      id: data.id,
      message: String(error?.stack ?? error),
    });
  }
};
