// The button that stops a background job (取消, or 暂停 where what was fetched stays). A refusal (the job is another
// WeQuant's, say) is said beside it: the job then goes on. It cannot be pressed while the job cannot be stopped, as for
// the moment it saves what it has.
import { useCallMutation } from "../api/client";
import type { JobInfo } from "../api/types.gen";
import { Problem } from "./Problem";

export function StopJob({ job, label, className, onStop }: { job: JobInfo; label: string; className: string; onStop?: () => void }) {
  const stop = useCallMutation("jobs_cancel");
  return (
    <>
      <button
        type="button"
        className={className}
        disabled={stop.isPending || job.cancellable === false}
        onClick={() =>
          stop.mutateAsync({ id: job.id }).then(
            () => onStop?.(),
            () => undefined,
          )
        }
      >
        {label}
      </button>
      {stop.isError && <Problem error={stop.error} />}
    </>
  );
}
