import { useState } from 'react';
import { MotionConfig, motion } from 'motion/react';
import { CapsuleStrip } from './components/CapsuleStrip';
import { HeaderBar } from './components/HeaderBar';
import { LivingBranchStage } from './components/LivingBranchStage';
import { ResultStream } from './components/ResultStream';
import { StudioDrawer } from './components/StudioDrawer';
import { ToastStack } from './components/UiPrimitives';
import { useXMapSeek } from './hooks/useXMapSeek';
import type { DrawerTab } from './types';
import styles from './variant-c.module.css';

export const VARIANT_META = {
  id: 'variant-c',
  name: '笺络 · 宣纸舆图',
  tagline: '温润宣纸质感与活体枝脉导图舞台，一眼直达思维节点',
  model: 'Gemini-4-Neon',
} as const;

export function VariantC() {
  const state = useXMapSeek();
  const [drawerOpen, setDrawerOpen] = useState(false);
  const [drawerTab, setDrawerTab] = useState<DrawerTab>('library');

  const openStudio = (tab: DrawerTab = 'library') => {
    setDrawerTab(tab);
    setDrawerOpen(true);
  };

  return (
    <MotionConfig reducedMotion="user">
      <div data-variant="variant-c" className={styles.root}>
        <div className={styles.paperGrain} aria-hidden="true" />

        <motion.div
          className={styles.shell}
          initial={{ opacity: 0, y: 10 }}
          animate={{ opacity: 1, y: 0 }}
          transition={{ duration: 0.42, ease: [0.22, 1, 0.36, 1] }}
        >
          <HeaderBar
            query={state.query}
            onQueryChange={state.setQuery}
            searchMode={state.searchMode}
            onSearchModeChange={state.setSearchMode}
            searching={state.searching}
            indexingStatus={state.indexingStatus}
            semanticStatus={state.semanticStatus}
            onOpenStudio={() => openStudio('library')}
            onBrandClick={() => {
              state.setSelectedCapsule(null);
              state.setStageTab('branch');
            }}
          />

          <CapsuleStrip
            capsules={state.capsules}
            selectedCapsule={state.selectedCapsule}
            onSelectCapsule={state.setSelectedCapsule}
            onExcludeCapsule={(cap) => void state.excludeCapsule(cap)}
            onRestoreCapsule={(cap) => void state.restoreCapsule(cap)}
          />

          <main className={styles.workspace}>
            <ResultStream
              query={state.query}
              searchResponse={state.searchResponse}
              searching={state.searching}
              viewMode={state.viewMode}
              onViewModeChange={state.setViewMode}
              selection={state.selection}
              onSelectHit={state.selectHit}
              onOpenSemanticConfig={() => openStudio('semantic')}
            />

            <LivingBranchStage
              selection={state.selection}
              localTree={state.localTree}
              loadingTree={state.loadingTree}
              outline={state.outline}
              loadingOutline={state.loadingOutline}
              stageTab={state.stageTab}
              onStageTabChange={state.setStageTab}
              onFocusTopic={state.focusTopicInCurrentFile}
              onCopyBranch={() => void state.copyCurrentBranch()}
              onOpenInXMind={(locate) => void state.openCurrentInXMind(locate)}
              locateEnabled={state.settings.locateEnabled}
              onToggleLocate={(next) => void state.toggleLocatePreference(next)}
              onQuickSpark={(term) => state.setQuery(term)}
              isQueryEmpty={state.query.trim().length === 0}
            />
          </main>
        </motion.div>

        <StudioDrawer
          open={drawerOpen}
          tab={drawerTab}
          onTabChange={setDrawerTab}
          onClose={() => setDrawerOpen(false)}
          directories={state.directories}
          exclusions={state.exclusions}
          indexingStatus={state.indexingStatus}
          semanticStatus={state.semanticStatus}
          settings={state.settings}
          downloadProgress={state.downloadProgress}
          onAddDirectory={state.addDirectory}
          onToggleDirectory={state.toggleDirectory}
          onRescanDirectory={state.rescanDirectory}
          onRemoveDirectory={state.removeDirectory}
          onRemoveExclusion={state.removeExclusionById}
          onConfigureSemantic={state.configureSemantic}
          onSaveApiKey={state.saveApiKey}
          onClearApiKey={state.clearApiKey}
          onDownloadModel={state.downloadModel}
          onCancelDownload={state.cancelModelDownload}
          onTestSemantic={state.testSemanticConnection}
          onUpdateShortcut={state.updateShortcut}
          onToggleLocate={state.toggleLocatePreference}
        />

        <ToastStack toasts={state.toasts} />
      </div>
    </MotionConfig>
  );
}

export default VariantC;
