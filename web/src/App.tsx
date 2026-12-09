import React, { useEffect, useState } from 'react';
import { Tab1Explorer } from './components/tabs/Tab1Explorer';
import { Tab2Compare } from './components/tabs/Tab2Compare';
import { Tab3FlySandbox } from './components/tabs/Tab3FlySandbox';
import { Tab4ResearchStory } from './components/tabs/Tab4ResearchStory';
import { loadTest180Index, type Test180IndexData } from './data/haloData';

type ActiveTab = 'explorer' | 'compare' | 'fly' | 'story';

const TABS: Array<{ id: ActiveTab; idx: string; label: string }> = [
  { id: 'explorer', idx: '01', label: '720-FLIGHT EXPLORER' },
  { id: 'compare', idx: '02', label: 'MODEL COMPARISON' },
  { id: 'fly', idx: '03', label: 'FLY IT YOURSELF' },
  { id: 'story', idx: '04', label: 'RESEARCH & DATA' },
];

export const App: React.FC = () => {
  const [activeTab, setActiveTab] = useState<ActiveTab>('explorer');
  const [indexData, setIndexData] = useState<Test180IndexData | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let cancelled = false;
    loadTest180Index()
      .then((d) => {
        if (!cancelled) setIndexData(d);
      })
      .catch((e) => {
        if (!cancelled) setError(e instanceof Error ? e.message : String(e));
      });
    return () => {
      cancelled = true;
    };
  }, []);

  return (
    <div className="halo-app">
      <header className="halo-header">
        <div className="halo-brand">
          <div className="halo-brand-mark" aria-hidden="true" />
          <span className="halo-brand-title">HALO // SPACEBENCH</span>
          <span className="halo-brand-sub">6-DOF WASM ENGINE · DAGGER R2</span>
        </div>

        <nav className="halo-nav" role="tablist" aria-label="SpaceBench Demo Views">
          {TABS.map((t) => (
            <button
              key={t.id}
              type="button"
              role="tab"
              data-tab={t.id}
              aria-selected={activeTab === t.id}
              className="halo-nav-btn"
              onClick={() => setActiveTab(t.id)}
            >
              <span className="halo-nav-idx">{t.idx}</span>
              <span>{t.label}</span>
            </button>
          ))}
        </nav>

        <div className="halo-header-meta">
          <span className="halo-status-inline">
            <span className="halo-dot" />
            46.1% (249/540) · 46.7% JUDGE · @NDILANKA
          </span>
        </div>
      </header>

      <main className="halo-tab-stage">
        {error ? (
          <div style={{ padding: 32, color: 'var(--sb-alert)' }} className="sb-mono">
            Failed to load SpaceBench test-180 manifest: {error}
          </div>
        ) : !indexData ? (
          <div style={{ padding: 32 }} className="sb-micro">
            INITIALIZING SPACEBENCH 6-DOF WASM TELEMETRY INDEX…
          </div>
        ) : activeTab === 'explorer' ? (
          <Tab1Explorer flights={indexData.flights} />
        ) : activeTab === 'compare' ? (
          <Tab2Compare flights={indexData.flights} />
        ) : activeTab === 'fly' ? (
          <Tab3FlySandbox flights={indexData.flights} />
        ) : (
          <Tab4ResearchStory />
        )}
      </main>
    </div>
  );
};
