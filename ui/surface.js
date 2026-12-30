// What the comments are drawn on: the finished page, or its source while that is being edited.

const article = document.getElementById('article');
let surface = article;

export const current = () => surface;
export const editing = () => surface !== article;
export const setSurface = (element) => { surface = element ?? article; };
