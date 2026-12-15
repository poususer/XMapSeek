import { useEffect, useState } from 'react';
import { AnimatePresence, motion } from 'motion/react';
import { Eye, EyeOff, Folder, RotateCcw } from 'lucide-react';
import type { Capsule } from '../../../lib/types';
import type { SelectedCapsuleFilter } from '../hooks/useXMapSeek';
import styles from '../variant-c.module.css';

interface CapsuleStripProps {
  capsules: Capsule[];
  selectedCapsule: SelectedCapsuleFilter | null;
  onSelectCapsule: (next: SelectedCapsuleFilter | null) => void;
  onExcludeCapsule: (capsule: Capsule) => void;
  onRestoreCapsule: (capsule: Capsule) => void;
}

interface ContextMenuState {
  x: number;
  y: number;
  capsule: Capsule;
}

export function CapsuleStrip({
  capsules,
  selectedCapsule,
  onSelectCapsule,
  onExcludeCapsule,
  onRestoreCapsule,
}: CapsuleStripProps) {
  const [menu, setMenu] = useState<ContextMenuState | null>(null);

  useEffect(() => {
    if (!menu) return;
    const close = () => setMenu(null);
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') close();
    };
    window.addEventListener('mousedown', close);
    window.addEventListener('keydown', onKey);
    window.addEventListener('resize', close);
    return () => {
      window.removeEventListener('mousedown', close);
      window.removeEventListener('keydown', onKey);
      window.removeEventListener('resize', close);
    };
  }, [menu]);

  const totalVisibleFiles = capsules
    .filter((c) => !c.excluded)
    .reduce((sum, c) => sum + c.fileCount, 0);

  return (
    <div className={styles.capsuleRibbon} aria-label="目录范围筛选">
      <div className={styles.capsuleList}>
        <motion.button
          type="button"
          whileTap={{ scale: 0.97 }}
          className={`${styles.capsuleBtn} ${selectedCapsule === null ? styles.capsuleBtnActive : ''}`}
          onClick={() => onSelectCapsule(null)}
        >
          <span>全部导图</span>
          <span className={styles.capsuleCount}>{totalVisibleFiles}</span>
        </motion.button>

        {capsules.map((cap) => {
          const key = `${cap.dirId}:${cap.subdir}`;
          const isActive =
            !cap.excluded &&
            selectedCapsule !== null &&
            selectedCapsule.dirId === cap.dirId &&
            selectedCapsule.subdir === cap.subdir;

          return (
            <motion.button
              key={key}
              type="button"
              layout
              whileTap={{ scale: 0.97 }}
              className={`${styles.capsuleBtn} ${isActive ? styles.capsuleBtnActive : ''} ${cap.excluded ? styles.capsuleBtnExcluded : ''}`}
              title={
                cap.excluded
                  ? `已屏蔽「${cap.displayName}」，点击或右键恢复`
                  : cap.subdir
                    ? `点击筛选「${cap.displayName}」，右键可屏蔽此目录`
                    : `点击筛选「${cap.displayName}」`
              }
              onClick={() => {
                if (cap.excluded) {
                  onRestoreCapsule(cap);
                  return;
                }
                if (isActive) {
                  onSelectCapsule(null);
                } else {
                  onSelectCapsule({
                    dirId: cap.dirId,
                    subdir: cap.subdir,
                    displayName: cap.displayName,
                  });
                }
              }}
              onContextMenu={(e) => {
                e.preventDefault();
                const clampedX = Math.min(e.clientX, window.innerWidth - 210);
                const clampedY = Math.min(e.clientY, window.innerHeight - 130);
                setMenu({ x: clampedX, y: clampedY, capsule: cap });
              }}
            >
              {cap.excluded ? (
                <EyeOff size={12} />
              ) : (
                <Folder size={12} style={{ opacity: 0.72 }} />
              )}
              <span>{cap.displayName}</span>
              <span className={styles.capsuleCount}>
                {cap.excluded ? '已屏蔽' : cap.fileCount}
              </span>
            </motion.button>
          );
        })}
      </div>

      <span className={styles.capsuleHint}>右键子目录胶囊可屏蔽或恢复</span>

      <AnimatePresence>
        {menu && (
          <motion.div
            className={styles.contextMenu}
            style={{ left: menu.x, top: menu.y }}
            initial={{ opacity: 0, scale: 0.94, y: -4 }}
            animate={{ opacity: 1, scale: 1, y: 0 }}
            exit={{ opacity: 0, scale: 0.95, y: -4 }}
            transition={{ duration: 0.14 }}
            onMouseDown={(e) => e.stopPropagation()}
          >
            {menu.capsule.excluded ? (
              <button
                type="button"
                className={styles.contextMenuItem}
                onClick={() => {
                  onRestoreCapsule(menu.capsule);
                  setMenu(null);
                }}
              >
                <RotateCcw size={14} style={{ color: 'var(--vc-teal)' }} />
                <span>恢复「{menu.capsule.displayName}」</span>
              </button>
            ) : (
              <>
                <button
                  type="button"
                  className={styles.contextMenuItem}
                  onClick={() => {
                    onSelectCapsule({
                      dirId: menu.capsule.dirId,
                      subdir: menu.capsule.subdir,
                      displayName: menu.capsule.displayName,
                    });
                    setMenu(null);
                  }}
                >
                  <Eye size={14} />
                  <span>仅在此目录内检索</span>
                </button>
                {menu.capsule.subdir ? (
                  <button
                    type="button"
                    className={`${styles.contextMenuItem} ${styles.contextMenuDanger}`}
                    onClick={() => {
                      onExcludeCapsule(menu.capsule);
                      setMenu(null);
                    }}
                  >
                    <EyeOff size={14} />
                    <span>屏蔽此目录</span>
                  </button>
                ) : (
                  <div
                    style={{
                      padding: '6px 10px',
                      fontSize: 11.5,
                      color: 'var(--vc-ink-muted)',
                    }}
                  >
                    根目录散落文件暂不支持整体屏蔽
                  </div>
                )}
              </>
            )}
          </motion.div>
        )}
      </AnimatePresence>
    </div>
  );
}
