-- What kind of document a book is. Tags say what it is about; this says what it is. NULL means nobody
-- has said yet, which is so for every book added before this.
ALTER TABLE books ADD COLUMN document_type text
    CONSTRAINT books_document_type CHECK (document_type IN (
        'book', 'textbook', 'paper', 'thesis', 'research_notes', 'lecture_notes', 'slides', 'report',
        'manual'
    ));
