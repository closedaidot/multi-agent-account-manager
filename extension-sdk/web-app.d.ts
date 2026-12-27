/** Include only in the browser UI tsconfig. The bridge is scoped to one page. */
interface Window {
  readonly diehao: {
    request<T = unknown>(data: unknown): Promise<T>;
    onRefresh(listener: () => void): () => void;
    getState<T = unknown>(): T | undefined;
    setState(value: unknown): void;
  };
}
