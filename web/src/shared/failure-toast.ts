import { notify } from "./notify";

type Failure = { key: string; title: string };

/**
 * The failure half of a `useMutation`: a refusal raises one toast, and sending the same command again takes it away.
 * The words are read before the command goes, because the page may show another record by the time it answers. These
 * are mutation options, not `mutate` callbacks, so the toast comes even when the page is gone.
 */
export const failureToast = <Input = void>(describe: (input: Input) => Failure) => ({
  onMutate: (input: Input) => {
    const failure = describe(input);
    notify.dismiss(failure.key);
    return failure;
  },
  onError: (error: unknown, _input: Input, failure: Failure | undefined) => {
    if (failure) {
      notify.failure(failure.title, error, { key: failure.key });
    }
  },
});
