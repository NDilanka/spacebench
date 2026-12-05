import { simulateReplayInWasm } from './wasmCore';
import type { ReplayFileV1, SimulatedFlight } from '../types/replay';

export interface WorkerRequest {
  id: number;
  replay: ReplayFileV1;
  wasmUrl: string;
}

export type WorkerResponse =
  | { id: number; type: 'progress'; done: number; total: number }
  | { id: number; type: 'done'; flight: SimulatedFlight }
  | { id: number; type: 'error'; message: string };

self.onmessage = async (event: MessageEvent<WorkerRequest>) => {
  const { id, replay, wasmUrl } = event.data;
  try {
    const flight = await simulateReplayInWasm(replay, wasmUrl, (done, total) => {
      const msg: WorkerResponse = { id, type: 'progress', done, total };
      self.postMessage(msg);
    });
    const msg: WorkerResponse = { id, type: 'done', flight };
    self.postMessage(msg);
  } catch (err) {
    const msg: WorkerResponse = {
      id,
      type: 'error',
      message: err instanceof Error ? err.message : String(err),
    };
    self.postMessage(msg);
  }
};
