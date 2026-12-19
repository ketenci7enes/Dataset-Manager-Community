import { useOperationStatus } from '../hooks/useOperationStatus';

export function LiveAnnouncer() {
  const { announcement } = useOperationStatus();

  return (
    <>
      <div className="sr-only" role="status" aria-live="polite" aria-atomic="true">
        {announcement?.politeness === 'polite' ? announcement.text : ''}
      </div>
      <div className="sr-only" role="alert" aria-live="assertive" aria-atomic="true">
        {announcement?.politeness === 'assertive' ? announcement.text : ''}
      </div>
    </>
  );
}

export default LiveAnnouncer;
