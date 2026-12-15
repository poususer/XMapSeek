import { useState } from 'react';
import { AnimatePresence, MotionConfig, motion } from 'motion/react';
import { FolderPlus, SearchX, Settings } from 'lucide-react';
import { Button, IconButton, reveal, spring } from './Controls';
import { Landscape } from './Landscape';
import { Finder, Results, useSearch } from './Search';
import { MapPane } from './Map';
import { SettingsPanel, type Section } from './Settings';
import { hitKey, useLibrary, useNotice } from './library';
import './style.css';

export const VARIANT_META = {
  id: 'variant-a',
  name: '云岫',
  tagline: '在山水之间，循着一笔朱线读回整张导图',
  model: 'GPT-6.3-Astra',
};

const seal = new URL('./seal.svg', import.meta.url).href;

export default function VariantA() {
  const { notice, perform, notify } = useNotice();
  const library = useLibrary(notify);
  const search = useSearch(library);
  const [panel, setPanel] = useState<Section>();
  const [preview, setPreview] = useState(false);
  const [selection, setSelection] = useState(0);
  const manage = () => setPanel('library');
  const configure = () => setPanel('semantic');
  const empty = !search.query.trim();
  const indexing = library.indexing;
  const hasDirectories = !!library.directories.length;
  const status = !indexing ? '正在读取' : !hasDirectories ? '添加目录' :
    !library.directories.some(directory => directory.enabled) ? '目录已暂停' :
    indexing.failedFiles ? '部分索引失败' :
    { idle: '索引就绪', scanning: '正在扫描', indexing: '正在索引' }[indexing.state];

  return <MotionConfig reducedMotion="user" transition={spring}>
    <div data-variant="variant-a">
      <Landscape expanded={empty} />
      <main inert={!!panel} className={empty ? 'resting' : ''}>
        <header>
          <div className="brand"><img src={seal} alt="" width="36" height="36" />XMapSeek</div>
          <div className="utilities">
            <Button className="status" onClick={manage}>
              <i className={indexing?.failedFiles ? 'warn' : ''} />{status}
            </Button>
            <IconButton title="设置" onClick={manage}><Settings /></IconButton>
          </div>
        </header>
        <Finder library={library} search={search} perform={perform} manage={manage} />
        <AnimatePresence mode="wait">
          {!library.revision && library.startupError ?
            <motion.div key="startup" className="empty" {...reveal} role="status">
              {library.startupError}<Button className="soft" onClick={library.initialize}>重试</Button>
            </motion.div> : !empty && search.selected && !search.error ?
            <motion.div key="workspace" className={`workspace ${preview ? 'show-preview' : ''}`}
              initial={{ opacity: 0, y: 28 }} animate={{ opacity: 1, y: 0 }} exit={{ opacity: 0, y: 18 }}>
              <Results search={search} configure={configure} choose={hit => {
                search.setSelected(hit);
                setPreview(true);
                setSelection(value => value + 1);
              }} />
              <AnimatePresence mode="wait" initial={false}>
                <motion.div className="pane" key={hitKey(search.selected) + ':' + selection} {...reveal}>
                  <MapPane hit={search.selected} library={library} notify={notify} perform={perform}
                    back={() => setPreview(false)} />
                </motion.div>
              </AnimatePresence>
            </motion.div> :
            (empty || !!search.error || !!search.response) && <motion.div key="empty" className="empty" {...reveal} role="status">
              {search.error ? <>{search.error}<Button className="soft" onClick={search.retry}>重试</Button></> :
                !hasDirectories && library.revision ? <Button className="solid" onClick={manage}><FolderPlus />添加导图目录</Button> :
                  !empty && !search.loading && search.response && <>
                    <SearchX size={30} /><h2>没有找到相关节点</h2>
                    {search.response.degraded && <Button className="soft" onClick={configure}>检查语义搜索设置</Button>}
                    {library.scope && <Button className="soft" onClick={() => library.setScope(undefined)}>搜索全部目录</Button>}
                  </>}
            </motion.div>}
        </AnimatePresence>
      </main>
      <AnimatePresence>
        {panel && <SettingsPanel initial={panel} close={() => setPanel(undefined)}
          library={library} notify={notify} perform={perform} />}
      </AnimatePresence>
      <AnimatePresence>
        {notice && <motion.div className="notice" role="status" key={notice.id} {...reveal}>{notice.text}</motion.div>}
      </AnimatePresence>
    </div>
  </MotionConfig>;
}
