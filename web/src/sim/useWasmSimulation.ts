import { useEffect, useRef, useState } from 'react';
import { simulateReplayInWasm } from './wasmCore';
import type { WorkerRequest, WorkerResponse } from './wasmWorker';
import type { ReplayFileV1, SimulatedFlight } from '../types/replay';

const flightCache = new Map<string, SimulatedFlight>();

function cacheKey(replay: ReplayFileV1): string {
  return `${replay.id}::${replay.tier}::${replay.seed}::${replay.encoding}::${replay.actions.length}`;
}

function resolveWasmUrl(): string {
  return new URL('./wasm/spacebench_wasm.wasm', window.location.href).href;
}

export interface WasmSimState {
  flight: SimulatedFlight | null;
  loading: boolean;
  progress: { done: number; total: number };
  error: string | null;
}

export function useWasmSimulation(replay: ReplayFileV1 | null): WasmSimState {
  const [state, setState] = useState<WasmSimState>({
    flight: null,
    loading: false,
    progress: { done: 0, total: 0 },
    error: null,
  });

  const workerRef = useRef<Worker | null>(null);
  const reqIdRef = useRef(0);

  useEffect(() => {
    return () => {
      workerRef.current?.terminate();
      workerRef.current = null;
    };
  }, []);

  useEffect(() => {
    if (!replay) {
      setState({ flight: null, loading: false, progress: { done: 0, total: 0 }, error: null });
      return;
    }

    const key = cacheKey(replay);
    const cached = flightCache.get(key);
    if (cached) {
      setState({
        flight: cached,
        loading: false,
        progress: { done: replay.actions.length, total: replay.actions.length },
        error: null,
      });
      return;
    }

    let cancelled = false;
    const reqId = ++reqIdRef.current;
    const wasmUrl = resolveWasmUrl();

    setState({
      flight: null,
      loading: true,
      progress: { done: 0, total: replay.actions.length },
      error: null,
    });

    const runFallback = async () => {
      try {
        const flight = await simulateReplayInWasm(replay, wasmUrl, (done, total) => {
          if (!cancelled) {
            setState((prev) => ({ ...prev, progress: { done, total } }));
          }
        });
        if (!cancelled) {
          flightCache.set(key, flight);
          setState({
            flight,
            loading: false,
            progress: { done: replay.actions.length, total: replay.actions.length },
            error: null,
          });
        }
      } catch (err) {
        if (!cancelled) {
          setState({
            flight: null,
            loading: false,
            progress: { done: 0, total: replay.actions.length },
            error: err instanceof Error ? err.message : String(err),
          });
        }
      }
    };

    if (typeof Worker === 'undefined') {
      void runFallback();
      return () => {
        cancelled = true;
      };
    }

    try {
      if (!workerRef.current) {
        workerRef.current = new Worker(new URL('./wasmWorker.ts', import.meta.url), {
          type: 'module',
        });
      }
      const worker = workerRef.current;

      const onMessage = (event: MessageEvent<WorkerResponse>) => {
        const msg = event.data;
        if (msg.id !== reqId || cancelled) return;
        if (msg.type === 'progress') {
          setState((prev) => ({ ...prev, progress: { done: msg.done, total: msg.total } }));
        } else if (msg.type === 'done') {
          flightCache.set(key, msg.flight);
          setState({
            flight: msg.flight,
            loading: false,
            progress: { done: replay.actions.length, total: replay.actions.length },
            error: null,
          });
        } else if (msg.type === 'error') {
          setState({
            flight: null,
            loading: false,
            progress: { done: 0, total: replay.actions.length },
            error: msg.message,
          });
        }
      };

      const onError = () => {
        worker.removeEventListener('message', onMessage);
        worker.removeEventListener('error', onError);
        workerRef.current?.terminate();
        workerRef.current = null;
        if (!cancelled) {
          void runFallback();
        }
      };

      worker.addEventListener('message', onMessage);
      worker.addEventListener('error', onError);

      const req: WorkerRequest = { id: reqId, replay, wasmUrl };
      worker.postMessage(req);

      return () => {
        cancelled = true;
        worker.removeEventListener('message', onMessage);
        worker.removeEventListener('error', onError);
      };
    } catch {
      void runFallback();
      return () => {
        cancelled = true;
      };
    }
  }, [replay]);

  return state;
}
