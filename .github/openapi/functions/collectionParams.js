// A GET operation whose 200 body has `nextCursor` is a collection and must
// take the `limit` and `cursor` query parameters (api-guidelines, Collections).
export default (operation) => {
  const props = operation?.responses?.['200']?.content?.['application/json']?.schema?.properties;
  if (!props || !('nextCursor' in props)) return;
  const names = (operation.parameters ?? []).map((p) => p.name);
  const missing = ['limit', 'cursor'].filter((n) => !names.includes(n));
  if (missing.length > 0) {
    return [{ message: `Collection operation lacks the query parameter(s): ${missing.join(', ')}.` }];
  }
};
