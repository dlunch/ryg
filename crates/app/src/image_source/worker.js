/** Starts the program of the page once more, for `decodeImages` only. */
onmessage = async ({ data: [script, program, ...images] }) => {
  try {
    const { default: init, decodeImages } = await import(script);
    await init({ module_or_path: program });
    decodeImages(...images);
  } catch (error) {
    // The page hears of errors, but not of those in asynchronous functions.
    reportError(error);
  }
};
