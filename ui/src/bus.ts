// A few calls between parts of the page that are far apart in the tree.

type Handler<T> = (value: T) => void;

function channel<T>() {
  const handlers = new Set<Handler<T>>();
  return {
    emit(value: T) {
      handlers.forEach((h) => h(value));
    },
    on(handler: Handler<T>) {
      handlers.add(handler);
      return () => {
        handlers.delete(handler);
      };
    },
  };
}

/** Put `@name ` in the text box and focus it. */
export const mention = channel<string>();
/** Focus the text box. */
export const focusBox = channel<void>();
/** Go to the newest message and stay there. */
export const toLatest = channel<void>();
/** Scroll to a loaded message and mark it for a moment. */
export const toMessage = channel<number>();
/** Open one of the dialogs. */
export const openDialog = channel<'add' | 'usage' | 'clear' | 'search'>();
/** Scroll the chat by a page, up (-1) or down (1). */
export const page = channel<1 | -1>();
