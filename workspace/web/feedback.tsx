import { useState } from 'react';
import { api } from './api.ts';
import { Modal, useToast } from './ui.tsx';

/** Nav link that opens a note box. Sends to the same list as game table reports, with the page it came from. */
export function FeedbackLink() {
  const [open, setOpen] = useState(false);
  return (
    <>
      <a href="#" className="feedback" onClick={(e) => { e.preventDefault(); setOpen(true); }}>Feedback</a>
      {open && <FeedbackBox onClose={() => setOpen(false)} />}
    </>
  );
}

function FeedbackBox({ onClose }: { onClose: () => void }) {
  const toast = useToast();
  const [note, setNote] = useState('');
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string>();
  const send = async () => {
    setBusy(true); setErr(undefined);
    try {
      await api('/auth/table-reports', {
        method: 'POST',
        body: { kind: 'player', table: 'workspace', note, page: (window.location.hash.startsWith('#/') ? window.location.hash : '#/').slice(0, 200) },
      });
      toast('Sent. Thanks.');
      onClose();
    } catch (e) {
      setErr((e as Error).message);
      setBusy(false);
    }
  };
  return (
    <Modal title="Feedback" onClose={onClose}>
      <textarea
        className="textarea" autoFocus rows={5} maxLength={2000} value={note}
        style={{ width: '100%', boxSizing: 'border-box', fontFamily: 'inherit', fontSize: 14 }}
        onChange={(e) => setNote(e.target.value)}
        onKeyDown={(e) => { if (e.key === 'Enter' && (e.metaKey || e.ctrlKey) && note.trim() && !busy) send(); }}
      />
      {err && <div className="bad small">{err}</div>}
      <div className="bar" style={{ marginTop: 12 }}>
        <div className="grow" />
        <button className="btn" disabled={!note.trim() || busy} onClick={send}>Send</button>
      </div>
    </Modal>
  );
}
