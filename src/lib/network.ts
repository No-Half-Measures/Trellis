let lastOpId = 0;

/** A fresh id for a cancellable network operation (see `commands.cancelOp`). */
export const nextOpId = () => ++lastOpId;

/** Whether a failed push was rejected because the remote has commits we don't. */
export const isPushRejected = (stderr: string) =>
  /\[rejected\]|non-fast-forward|fetch first|stale info/.test(stderr);
