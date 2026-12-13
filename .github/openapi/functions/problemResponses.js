// Every operation has at least one 4xx response whose body is
// application/problem+json (RFC 9457, api-guidelines, Errors).
export default (operation) => {
  const hasProblem = Object.entries(operation?.responses ?? {}).some(
    ([code, response]) => /^4/.test(code) && response?.content?.['application/problem+json'],
  );
  if (!hasProblem) {
    return [{ message: 'No 4xx response with application/problem+json.' }];
  }
};
