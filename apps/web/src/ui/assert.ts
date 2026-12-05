// Checks at compile time: a type that only accepts `true`.

/** `Assert<X>` fails to compile unless `X` is `true`. */
export type Assert<T extends true> = T;
