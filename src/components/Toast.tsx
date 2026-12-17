import type { ToastItem } from '../hooks/useToast';
import { Icon } from './ui/Icon';

export function Toast({ toast }: { toast: ToastItem | null }) {
  return (
    <div className="toast-wrap" role="status" aria-live="polite">
      {toast && (
        <div key={toast.id} className={`toast toast--${toast.tone}`}>
          <Icon name={toast.tone === 'ok' ? 'check' : 'alert'} size={15} />
          {toast.text}
        </div>
      )}
    </div>
  );
}
